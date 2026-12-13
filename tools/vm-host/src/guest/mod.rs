mod options;

use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

pub use options::{ExecOptions, ExecResult, GuestDisplay, GuestError, GuestOptions};

use crate::clipboard::{CLIPBOARD_PORT, ClipboardLink};
use crate::console::{Console, Transcript, TranscriptSink};
use crate::display::DisplaySize;
use crate::display::{DisplayMode, DisplayRequest, Frame};
use crate::events::{HostEvent, Remote, StopRequest};
use crate::exec::{ExecRequest, exec};
use crate::exit::ExitReport;
use crate::input_device::InputCommand;
use crate::layers::layer_files;
use crate::net::host_policy;
use crate::vm::{RunningVm, VmConfig, VmError, start};
use std::sync::Arc;

const DISPLAY_REPLY_TIMEOUT: Duration = Duration::from_secs(30);
const STOP_GRACE: Duration = Duration::from_secs(15);
const STOP_CODE: i32 = 0;
const STOP_REASON: &str = "the guest was stopped by its owner";

#[derive(Debug, Clone)]
pub struct StopHandle {
    remote: Remote,
}

impl StopHandle {
    pub fn stop(&self) {
        let _ = self.remote.stop(StopRequest { code: STOP_CODE, reason: STOP_REASON.to_owned() });
    }
}

#[derive(Debug)]
pub struct Guest {
    vm: Mutex<RunningVm>,
    remote: Remote,
    clipboard: Arc<ClipboardLink>,
    transcript: Transcript,
    exit: Mutex<Option<ExitReport>>,
}

fn machine_config(
    options: GuestOptions,
    transcript: &Transcript,
    clipboard: &Arc<ClipboardLink>,
) -> Result<VmConfig, GuestError> {
    let network = if options.network { Some(host_policy().map_err(GuestError::Interfaces)?) } else { None };
    Ok(VmConfig {
        kernel: options.kernel,
        smp_kernel: Some(options.smp_kernel),
        cpus: options.cpus,
        memory_mib: options.memory_mib,
        layers: layer_files(&options.layers)?,
        disks: options.disks,
        console: Console::new(Box::new(TranscriptSink::new(transcript))),
        log: options.log,
        vsock_handlers: vec![(CLIPBOARD_PORT, clipboard.handler())],
        display: options.display.map(|display| display.size),
        display_dpi: options.display.and_then(|display| display.dpi),
        network,
        sound: options.sound,
    })
}

impl Guest {
    pub fn boot(options: GuestOptions) -> Result<Self, GuestError> {
        let transcript = Transcript::default();
        let clipboard = ClipboardLink::new(options.log.clone());
        let vm = start(machine_config(options, &transcript, &clipboard)?)?;
        Ok(Self { remote: vm.remote(), vm: Mutex::new(vm), clipboard, transcript, exit: Mutex::new(None) })
    }

    pub fn exec(&self, file: &str, args: &[&str], options: &ExecOptions) -> Result<ExecResult, GuestError> {
        let args: Vec<String> = args.iter().map(|argument| (*argument).to_owned()).collect();
        let request = ExecRequest {
            file,
            args: &args,
            user: &options.user,
            connect_timeout: options.timeout,
            session_timeout: options.timeout,
        };
        let outcome = exec(&self.remote, &request, &mut |_| {}, &mut |_| {})?;
        Ok(ExecResult {
            stdout: String::from_utf8_lossy(&outcome.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&outcome.stderr).into_owned(),
            exit_code: outcome.exit_code,
        })
    }

    pub fn read_frame(&self) -> Result<Option<Frame>, GuestError> {
        let (reply, answer) = channel();
        self.remote.send(HostEvent::Display(DisplayRequest::Frame(reply)))?;
        answered(&answer)
    }

    pub fn display_mode(&self) -> Result<Option<DisplayMode>, GuestError> {
        let (reply, answer) = channel();
        self.remote.send(HostEvent::Display(DisplayRequest::Mode(reply)))?;
        answered(&answer)
    }

    pub fn update_display_size(&self, size: DisplaySize) -> Result<(), GuestError> {
        Ok(self.remote.send(HostEvent::Display(DisplayRequest::Resize(size)))?)
    }

    pub fn input(&self, command: InputCommand) -> Result<(), GuestError> {
        Ok(self.remote.send(HostEvent::Input(command))?)
    }

    #[must_use]
    pub fn clipboard(&self) -> &ClipboardLink {
        &self.clipboard
    }

    #[must_use]
    pub fn stop_handle(&self) -> StopHandle {
        StopHandle { remote: self.remote.clone() }
    }

    #[must_use]
    pub fn console_text(&self) -> String {
        self.transcript.text()
    }

    pub fn wait_exit(&self, timeout: Duration) -> Option<ExitReport> {
        let mut known = self.exit.lock().unwrap_or_else(PoisonError::into_inner);
        if known.is_none() {
            let outcome = self.vm.lock().unwrap_or_else(PoisonError::into_inner).wait_timeout(timeout)?;
            *known = outcome.ok();
        }
        known.clone()
    }

    pub fn stop(&self) -> Option<ExitReport> {
        self.vm.lock().unwrap_or_else(PoisonError::into_inner).stop(STOP_CODE, STOP_REASON);
        self.wait_exit(STOP_GRACE)
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn answered<T>(answer: &std::sync::mpsc::Receiver<T>) -> Result<T, GuestError> {
    answer.recv_timeout(DISPLAY_REPLY_TIMEOUT).map_err(|error| match error {
        RecvTimeoutError::Timeout => GuestError::NoAnswer,
        RecvTimeoutError::Disconnected => GuestError::Vm(VmError::EndedEarly),
    })
}

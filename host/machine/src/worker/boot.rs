use std::cell::RefCell;
use std::rc::Rc;

use host_browser::{Answer, Handle, abi, executor};
use host_core::{
    BootSpec, BootStage, DiskSpec, DisplaySize, ExitInfo, ExitResult, FromWorker, KernelSource, Notify,
    Progress, Runtime, oneshot,
};

use super::Worker;
use super::server::Server;
use crate::abi::with_machine;
use crate::kernel::{BootRequest, Hooks, Stage, has_boot_sections, load_module, start_boot, with_kernel};
use crate::shared::platform;

const MISSING_SECTIONS: &str = "the kernel file does not contain an initial file system and a command line";
const EXIT_SAVE_WAIT_MS: u64 = 10_000;
const BOOT_FAILURE_CODE: i32 = 1;
const DISK_DONE: u32 = 0;

#[derive(Debug)]
struct Failure {
    stage: BootStage,
    message: String,
}

fn failure(stage: BootStage, message: impl Into<String>) -> Failure {
    Failure { stage, message: message.into() }
}

#[derive(Debug, Clone)]
enum Started {
    Running,
    Exited,
    Failed(String),
}

fn awaited() -> (Answer, host_core::Completion<(u32, String)>) {
    let (sender, completion) = oneshot();
    let slot = RefCell::new(Some(sender));
    let answer: Answer = Rc::new(move |status, text| {
        if let Some(sender) = slot.borrow_mut().take() {
            sender.send((status, text.to_owned()));
        }
    });
    (answer, completion)
}

pub async fn run(worker: Rc<Worker>, spec: BootSpec) {
    if let Err(failed) = start(&worker, spec).await {
        worker.flush_output();
        worker.post(&FromWorker::BootError { stage: failed.stage, message: failed.message });
    }
}

async fn kernel_module(spec: &BootSpec) -> Result<Handle, Failure> {
    match spec.kernel {
        KernelSource::Module(module) => Ok(module),
        KernelSource::Bytes(bytes) => {
            let length = usize::try_from(abi::length_of(bytes)).unwrap_or_default();
            load_module(bytes, length, spec.cpus > 1)
                .await
                .map_err(|message| failure(BootStage::Compile, message))
        }
    }
}

fn start_disk(disk: &DiskSpec, kernel: Handle) -> host_core::Completion<(u32, String)> {
    let (answer, completion) = awaited();
    with_machine(|machine| match disk {
        DiskSpec::Http { url, size } => {
            machine.open_layer(url.clone(), host_browser::js::wide(*size), answer);
        }
        DiskSpec::Data { name, version, size } => {
            let request =
                machine.data_request(kernel, name.clone(), version.clone(), host_browser::js::wide(*size));
            machine.open_data_disk(request, answer);
        }
    });
    completion
}

async fn open_disks(spec: &BootSpec, kernel: Handle) -> Result<(), Failure> {
    let waits: Vec<_> =
        spec.layers.iter().chain(spec.disks.iter()).map(|disk| start_disk(disk, kernel)).collect();
    let mut first = None;
    for wait in waits {
        let (status, text) = wait.await;
        if status != DISK_DONE {
            first.get_or_insert(text);
        }
    }
    let Some(text) = first else { return Ok(()) };
    with_machine(|machine| machine.close_disks());
    Err(failure(BootStage::Boot, text))
}

fn connect(worker: &Rc<Worker>, spec: &BootSpec) {
    let input = Rc::clone(worker);
    with_machine(|machine| {
        machine.connect(Rc::new(move |mask| input.post(&FromWorker::InputState(mask))));
        if let Some(display) = spec.display {
            let size = worker.display.get().unwrap_or(display);
            machine.enable_input();
            let changed = Rc::clone(worker);
            machine.enable_display(
                DisplaySize { width: size.width, height: size.height },
                size.dpi,
                Rc::new(move |width, height| {
                    let mode = (width != 0).then_some(host_core::DisplayMode { width, height });
                    changed.post(&FromWorker::Display(mode));
                }),
            );
            let buffered = Rc::clone(worker);
            machine.enable_frames(Rc::new(move |buffer, capacity| {
                buffered.post(&FromWorker::FrameBuffer { buffer, capacity: capacity as u64 });
            }));
        }
        if let Some(ring) = spec.sound {
            machine.enable_sound(ring);
        }
        if let Some(servers) = &spec.net_servers {
            machine.enable_network(servers.clone());
        }
    });
}

fn progress_of(stage: Stage) -> Progress {
    match stage {
        Stage::Memory { mib, requested_mib, failures } => Progress::Memory { mib, requested_mib, failures },
        Stage::Instantiate => Progress::Instantiate,
        Stage::Start => Progress::Start,
    }
}

fn hooks(worker: &Rc<Worker>, started: &Notify<Started>) -> Hooks {
    let (writer, staged, exited, failed) =
        (Rc::clone(worker), Rc::clone(worker), Rc::clone(worker), started.clone());
    let (start_stage, start_exit) = (started.clone(), started.clone());
    Hooks {
        write: Rc::new(move |address, length| writer.write_output(address, length)),
        stage: Rc::new(move |stage| {
            let running = stage == Stage::Start;
            staged.post(&FromWorker::Progress(progress_of(stage)));
            if running {
                start_stage.settle(Started::Running);
            }
        }),
        exit: Rc::new(move |result, error| {
            if let Some(error) = error {
                abi::release(error);
            }
            start_exit.settle(Started::Exited);
            finish(Rc::clone(&exited), result.clone());
        }),
        failed: Rc::new(move |message| failed.settle(Started::Failed(message.to_owned()))),
    }
}

async fn start(worker: &Rc<Worker>, spec: BootSpec) -> Result<(), Failure> {
    let kernel = kernel_module(&spec).await?;
    if !has_boot_sections(kernel) {
        return Err(failure(BootStage::Boot, MISSING_SECTIONS));
    }
    open_disks(&spec, kernel).await?;
    connect(worker, &spec);
    worker.go_live(Server::attach(spec.shared, platform().own()));
    let started = Notify::new();
    with_kernel(|kernel| kernel.connect(hooks(worker, &started)));
    start_boot(BootRequest {
        module: kernel,
        memory_mib: spec.memory_mib,
        fallbacks: spec.fallback_mib.clone(),
        cpus: f64::from(spec.cpus),
        console: spec.console,
    });
    if let Started::Failed(message) = started.wait().await {
        with_kernel(|kernel| kernel.stop(Some(BOOT_FAILURE_CODE), Some(&message)));
        return Err(failure(BootStage::Boot, message));
    }
    worker.post(&FromWorker::Started { memory_mib: spec.memory_mib });
    Ok(())
}

fn finish(worker: Rc<Worker>, result: ExitResult) {
    executor().spawn(async move {
        worker.detach_server();
        worker.flush_output();
        let settled = Notify::new();
        let (disks, timeout) = (settled.clone(), settled.clone());
        with_machine(|machine| {
            machine.disks_settled(Rc::new(move |_, _| disks.settle(())));
        });
        let elapsed = platform().sleep(EXIT_SAVE_WAIT_MS);
        executor().spawn(async move {
            elapsed.await;
            timeout.settle(());
        });
        settled.wait().await;
        with_machine(|machine| machine.close_disks());
        worker.post(&FromWorker::Exit(ExitInfo {
            code: result.code,
            reason: result.reason,
            kind: result.kind,
        }));
    });
    executor().run();
}

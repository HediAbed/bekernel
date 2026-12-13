use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

use device_block::{BlockHost, report_info};
use device_kit::number::exact_u64;
use host_browser::{
    Answer, BrowserHost, BrowserPlatform, Handle, Notify, NotifyPair, SharedRing, SocketEvent, abi, executor,
};
use host_core::{
    DataDiskRequest, DiskBackend, DiskError, DiskSet, DisplaySize, Env, ErrorSink, Finish, IRQ_BLOCK,
    IRQ_INPUT, InputCommand, InputPort, Runtime, SocketId, SoundPort, SoundRingWriter, open_data_disk,
    open_layer,
};
use kernel_abi::DATADISK_SECTION;

use crate::kernel::raise_line;
use crate::network::NetworkPort;
use crate::screen::{FrameSink, Screen};
use crate::shared::platform;
use crate::syncs::{flushed, persistent_count, settled};
use crate::vsock::{ClipboardCallbacks, VsockPort};

const DONE: u32 = 0;
const FAILED: u32 = 1;
const NO_DISK_SLOT: &str = "no disk slot is available";
const NO_TEMPLATE: &str = "no template (the kernel file does not contain the section bekernel.datadisk)";
const INFO_WRITTEN: i32 = 0;
const NO_NETWORK: i64 = -1;
const NO_FRAME: i64 = 0;

pub struct Machine {
    platform: Rc<BrowserPlatform>,
    input_state: Option<Notify>,
    sound: SoundPort<SharedRing>,
    input: InputPort,
    env: Env,
    disks: Rc<DiskSet>,
    block: Rc<BlockHost>,
    backend: DiskBackend,
    disk_error: Rc<RefCell<Option<Answer>>>,
    screen: Screen,
    network: Option<NetworkPort>,
    vsock: VsockPort,
}

impl std::fmt::Debug for Machine {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Machine")
    }
}

fn describe(error: &DiskError) -> String {
    format!("{}: {error}", error.name())
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

impl Machine {
    #[must_use]
    pub fn new() -> Self {
        let platform = platform();
        let env = Env::new(&platform, executor());
        let disks = Rc::new(DiskSet::default());
        let block = Rc::new(BlockHost::default());
        let finish: Finish = {
            let (platform, block) = (Rc::clone(&platform), Rc::clone(&block));
            Rc::new(move |request, failed| {
                let mut host = platform.host(Some(IRQ_BLOCK));
                if block.complete(&mut host, request, failed).is_err() {
                    platform.log(&format!(
                        "[host] block: the result of request {request} cannot be written to the guest memory"
                    ));
                }
            })
        };
        let backend = DiskBackend::new(env.clone(), Rc::clone(&disks), finish);
        let screen = Screen::new(&platform);
        let vsock = VsockPort::new(&platform);
        Self {
            platform,
            input_state: None,
            sound: SoundPort::default(),
            input: InputPort::default(),
            env,
            disks,
            block,
            backend,
            disk_error: Rc::new(RefCell::new(None)),
            screen,
            network: None,
            vsock,
        }
    }

    pub fn attach_own(&mut self, memory: Handle) {
        self.platform.attach_own(memory);
    }

    pub fn attach_guest(&mut self, memory: Handle) {
        self.platform.attach_guest(memory);
    }

    pub fn connect(&mut self, input_state: Notify) {
        self.platform.attach_raise(raise_line);
        self.input_state = Some(input_state);
    }

    pub fn connect_host(&mut self, log: Answer, disk_error: Answer) {
        self.platform.attach_log(log);
        *self.disk_error.borrow_mut() = Some(disk_error);
    }

    pub fn enable_input(&mut self) {
        self.input = InputPort::new(true);
    }

    pub fn enable_display(&mut self, size: DisplaySize, dpi: Option<f64>, changed: NotifyPair) {
        self.screen.enable_display(size, dpi, changed);
    }

    pub fn enable_frames(&mut self, buffered: FrameSink) {
        self.screen.enable_frames(buffered);
    }

    pub fn screen(&mut self) -> &mut Screen {
        &mut self.screen
    }

    pub fn enable_sound(&mut self, ring: Handle) {
        self.sound = SoundPort::new(SoundRingWriter::new(SharedRing::new(ring, self.platform.own())));
    }

    fn silent_host(&self) -> BrowserHost {
        self.platform.host(None)
    }

    fn input_host(&self) -> BrowserHost {
        self.platform.host(Some(IRQ_INPUT))
    }

    pub fn sound_init(&self) -> i64 {
        self.sound.init()
    }

    pub fn sound_event(&mut self, code: u32, rate: u32, channels: u32, format: u32) {
        self.sound.event(code, rate, channels, format);
    }

    pub fn sound_write(&mut self, address: u64, bytes: u64) -> i64 {
        self.sound.write(&mut self.silent_host(), address, bytes)
    }

    pub fn input_init(&mut self) -> i64 {
        self.input.init()
    }

    pub fn input_read(&mut self, address: u64, max: i64) -> i64 {
        self.input.read(&mut self.input_host(), address, max)
    }

    pub fn input_state(&mut self, mask: u32) {
        let open = self.input.set_open(&mut self.input_host(), mask);
        if let Some(notify) = &self.input_state {
            notify(open);
        }
    }

    pub fn input_command(&mut self, command: InputCommand) {
        self.input.apply(&mut self.input_host(), command);
    }

    pub fn block_info(&mut self, device: u32, address: u64) -> i32 {
        let mut host = self.silent_host();
        match report_info(&mut host, &mut self.backend, device, address) {
            Ok(()) => INFO_WRITTEN,
            Err(refusal) => refusal.status(),
        }
    }

    pub fn block_submit(&mut self, request: u64) -> i32 {
        let mut host = self.silent_host();
        match self.block.submit(&mut host, &mut self.backend, request) {
            Ok(submitted) => submitted.status(),
            Err(refusal) => refusal.status(),
        }
    }

    pub fn block_reap(&self) -> u64 {
        self.block.reap()
    }

    fn error_sink(&self, index: usize) -> ErrorSink {
        let callback = Rc::clone(&self.disk_error);
        Rc::new(move |error: &DiskError| {
            let callback = callback.borrow().clone();
            if let Some(callback) = callback {
                callback(u32::try_from(index).unwrap_or(u32::MAX), &describe(error));
            }
        })
    }

    pub fn open_layer(&self, url: String, size: f64, done: Answer) {
        let Some(index) = self.disks.reserve() else {
            done(FAILED, NO_DISK_SLOT);
            return;
        };
        let (env, disks) = (self.env.clone(), Rc::clone(&self.disks));
        let size = exact_u64(size).unwrap_or_default();
        self.env.executor.spawn(async move {
            match open_layer(&env, &url, size).await {
                Ok(disk) => {
                    disks.fill(index, disk);
                    done(DONE, "");
                }
                Err(error) => done(FAILED, &error.to_string()),
            }
        });
        self.env.executor.run();
    }

    pub fn open_data_disk(&self, request: Option<DataDiskRequest>, done: Answer) {
        let Some(request) = request else {
            done(FAILED, NO_TEMPLATE);
            return;
        };
        let Some(index) = self.disks.reserve() else {
            done(FAILED, NO_DISK_SLOT);
            return;
        };
        let sink = self.error_sink(index);
        let (env, disks) = (self.env.clone(), Rc::clone(&self.disks));
        self.env.executor.spawn(async move {
            match open_data_disk(&env, request, sink).await {
                Ok(disk) => {
                    disks.fill(index, disk);
                    done(DONE, "");
                }
                Err(error) => done(FAILED, &error.to_string()),
            }
        });
        self.env.executor.run();
    }

    pub fn data_request(
        &self,
        module: Handle,
        name: String,
        version: String,
        size: f64,
    ) -> Option<DataDiskRequest> {
        let section = abi::custom_section_of(module, DATADISK_SECTION)?;
        let template_length = usize::try_from(abi::length_of(section)).unwrap_or_default();
        let template = self.platform.read_bytes(section, 0, template_length);
        abi::release(section);
        Some(DataDiskRequest { template, name, version, size: exact_u64(size).unwrap_or_default() })
    }

    pub fn persistent_disks(&self) -> u32 {
        persistent_count(&self.disks)
    }

    pub fn sync_flushed(&self) -> impl Future<Output = ()> + use<> {
        flushed(&self.disks)
    }

    pub fn disks_settled(&self, done: Answer) {
        settled(&self.env, &self.disks, done);
    }

    pub fn enable_network(&mut self, urls: Vec<String>) {
        self.network = Some(NetworkPort::new(&self.platform, urls));
    }

    pub fn net_init(&mut self, address: u64) -> i64 {
        self.network.as_mut().map_or(NO_NETWORK, |port| port.init(address))
    }

    pub fn net_send(&mut self, address: u64, length: i64) -> i64 {
        self.network.as_mut().map_or(length, |port| port.send(address, length))
    }

    pub fn net_rx_len(&self) -> i64 {
        self.network.as_ref().map_or(NO_FRAME, NetworkPort::rx_len)
    }

    pub fn net_recv(&mut self, address: u64, max: i64) -> i64 {
        self.network.as_mut().map_or(NO_FRAME, |port| port.recv(address, max))
    }

    pub fn network_socket_event(&mut self, socket: SocketId, event: SocketEvent) {
        if let Some(port) = self.network.as_mut() {
            port.socket_event(socket, event);
        }
    }

    pub fn network_wake(&mut self) {
        if let Some(port) = self.network.as_mut() {
            port.wake();
        }
    }

    pub fn enable_clipboard(&mut self, text: Answer, sent: Answer) {
        self.vsock.enable_clipboard(ClipboardCallbacks { text, sent });
    }

    pub fn clipboard_send(&mut self, id: u32, text: &str) {
        self.vsock.send_text(id, text);
    }

    pub fn vsock_init(&mut self, guest_cid: u32, receive_max: u32) -> i32 {
        self.vsock.init(guest_cid, receive_max)
    }

    pub fn vsock_send(&mut self, header: u64, payload: u64, length: u32) -> i32 {
        self.vsock.send(header, payload, length)
    }

    pub fn vsock_rx_len(&self) -> i32 {
        self.vsock.rx_len()
    }

    pub fn vsock_recv(&mut self, buffer: u64, max: u32) -> i32 {
        self.vsock.recv(buffer, max)
    }

    pub fn vsock_wake(&mut self) {
        self.vsock.wake();
    }

    pub fn close_links(&mut self) {
        self.vsock.shutdown();
        if let Some(port) = self.network.as_mut() {
            port.close();
        }
    }

    pub fn read_text(&self, source: Handle, length: usize) -> String {
        self.platform.read_text(source, length)
    }

    pub fn read_text_at(&self, source: Handle, offset: usize, length: usize) -> String {
        String::from_utf8_lossy(&self.platform.read_bytes(source, offset, length)).into_owned()
    }

    pub fn close_disks(&self) {
        for disk in self.disks.all() {
            disk.close();
        }
    }
}

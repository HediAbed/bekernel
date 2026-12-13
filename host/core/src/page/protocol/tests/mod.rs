use super::*;
use crate::{DisplayMode, ExitKind, Handle};

fn through_the_wire(message: &ToWorker) -> ToWorker {
    ToWorker::decode(&message.encode()).unwrap()
}

fn back(message: &FromWorker) -> FromWorker {
    FromWorker::decode(&message.encode()).unwrap()
}

fn spec() -> BootSpec {
    BootSpec {
        kernel: KernelSource::Bytes(Handle::new(5)),
        layers: vec![DiskSpec::Http { url: "https://host/a.erofs".to_owned(), size: 4_096 }],
        disks: vec![DiskSpec::Data {
            name: "disk".to_owned(),
            version: "v3".to_owned(),
            size: 17_179_869_184,
        }],
        net_servers: Some(vec!["wss://host/wisp/".to_owned(), "wss://other/".to_owned()]),
        memory_mib: 4096,
        fallback_mib: vec![3072, 2048],
        cpus: 4,
        display: Some(SizeRequest { width: 1280, height: 800, dpi: Some(96.0) }),
        shared: Handle::new(6),
        console: Some(Handle::new(7)),
        sound: None,
    }
}

#[test]
fn a_boot_message_keeps_every_field_and_the_objects_it_names() {
    let boot = ToWorker::Boot(Box::new(spec()));
    assert_eq!(through_the_wire(&boot), boot);
}

#[test]
fn a_boot_message_of_a_compiled_module_without_network_display_or_console_round_trips() {
    let bare = BootSpec {
        kernel: KernelSource::Module(Handle::new(2)),
        layers: Vec::new(),
        disks: Vec::new(),
        net_servers: None,
        memory_mib: 1,
        fallback_mib: Vec::new(),
        cpus: 1,
        display: None,
        shared: Handle::new(3),
        console: None,
        sound: None,
    };
    let boot = ToWorker::Boot(Box::new(bare));
    assert_eq!(through_the_wire(&boot), boot);
}

#[test]
fn only_the_kernel_bytes_are_transferred() {
    let wire = ToWorker::Boot(Box::new(spec())).encode();
    assert_eq!(wire.transfer, 1);
    let module = BootSpec { kernel: KernelSource::Module(Handle::new(5)), ..spec() };
    assert_eq!(ToWorker::Boot(Box::new(module)).encode().transfer, 0);
}

#[test]
fn a_boot_message_without_its_shared_control_is_refused() {
    let mut wire = ToWorker::Boot(Box::new(spec())).encode();
    wire.objects[1] = NO_OBJECT;
    assert_eq!(ToWorker::decode(&wire), Err(DecodeError::Object(1)));
}

#[test]
fn the_small_messages_round_trip() {
    let size = SizeRequest { width: 800, height: 600, dpi: None };
    for message in [
        ToWorker::Sync,
        ToWorker::DisplaySize { size, hotplug: true },
        ToWorker::Kick,
        ToWorker::JitStats,
        ToWorker::Clipboard { id: 3, text: "text \u{e9}".to_owned() },
    ] {
        assert_eq!(through_the_wire(&message), message);
    }
}

#[test]
fn a_kick_has_no_bytes_to_read() {
    assert_eq!(ToWorker::Kick.encode().bytes, Vec::<u8>::new());
}

#[test]
fn a_request_for_the_jit_counters_has_no_bytes_to_read() {
    assert_eq!(ToWorker::JitStats.encode().bytes, Vec::<u8>::new());
}

#[test]
fn the_messages_from_the_worker_round_trip() {
    let messages = [
        FromWorker::Ready,
        FromWorker::Output(vec![0, 255, 7]),
        FromWorker::Log("a line".to_owned()),
        FromWorker::Progress(Progress::Worker),
        FromWorker::Progress(Progress::Download { loaded: 5, total: 10, done: false }),
        FromWorker::Progress(Progress::Compile),
        FromWorker::Progress(Progress::Compiled { ms: 12.5 }),
        FromWorker::Progress(Progress::Memory {
            mib: 2048,
            requested_mib: 4096,
            failures: vec!["a".to_owned()],
        }),
        FromWorker::Progress(Progress::Instantiate),
        FromWorker::Progress(Progress::Start),
        FromWorker::Started { memory_mib: 4096 },
        FromWorker::BootError { stage: BootStage::Memory, message: "no".to_owned() },
        FromWorker::DiskError(DiskFailure { index: 2, message: "DiskError: x".to_owned() }),
        FromWorker::Display(Some(DisplayMode { width: 640, height: 480 })),
        FromWorker::Display(None),
        FromWorker::InputState(5),
        FromWorker::FrameBuffer { buffer: Handle::new(8), capacity: 1_000_000 },
        FromWorker::ClipboardText("copied".to_owned()),
        FromWorker::ClipboardSent { id: 4, error: String::new() },
        FromWorker::Exit(ExitInfo { code: -3, reason: "bye".to_owned(), kind: ExitKind::Fatal }),
    ];
    for message in messages {
        assert_eq!(back(&message), message);
    }
}

#[test]
fn every_exit_kind_survives_the_wire() {
    for kind in ExitKind::ALL {
        let exit = FromWorker::Exit(ExitInfo { code: 0, reason: String::new(), kind });
        assert_eq!(back(&exit), exit);
    }
}

#[test]
fn a_truncated_or_unknown_message_is_named_and_refused() {
    let mut wire = FromWorker::Started { memory_mib: 1 }.encode();
    wire.bytes.truncate(2);
    assert!(matches!(FromWorker::decode(&wire), Err(DecodeError::Short(_))));
    assert_eq!(FromWorker::decode(&Wire::plain(99, Vec::new())), Err(DecodeError::Kind(99)));
    assert_eq!(ToWorker::decode(&Wire::plain(99, Vec::new())), Err(DecodeError::Kind(99)));
    let mut exit =
        FromWorker::Exit(ExitInfo { code: 0, reason: String::new(), kind: ExitKind::Halt }).encode();
    exit.bytes[4] = 99;
    assert!(matches!(FromWorker::decode(&exit), Err(DecodeError::Code(99, _))));
}

#[test]
fn text_that_is_not_utf8_is_refused() {
    let mut wire = ToWorker::Clipboard { id: 1, text: "ab".to_owned() }.encode();
    let last = wire.bytes.len() - 1;
    wire.bytes[last] = 0xff;
    assert!(matches!(ToWorker::decode(&wire), Err(DecodeError::Text(_))));
}

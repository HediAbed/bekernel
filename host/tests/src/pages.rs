use std::cell::RefCell;
use std::rc::Rc;

use host_browser::js::{self, Arg, Js, Value};
use host_browser::{answer, on};
use host_core::{
    BootStage, CONTROL_SIZE, ControlWord, EvdevOp, ExitInfo, ExitKind, FromWorker, KernelSource, Progress,
    RING_BYTES, SOUND_RING_RATE_HZ, SizeRequest, ToWorker,
};

use crate::desk::{
    Desk, audio_rates, element, fire, forget_audio, is_hidden, js_failed, key, pause, text_of, until,
    with_desk,
};
use crate::harness::{Case, Verdict, asynchronous, ensure, ensure_eq};

const WIDTH: u32 = 8;
const HEIGHT: u32 = 4;
const SETTLE_MS: f64 = 120.0;
const FIRST_PIXEL: [u8; 4] = [0x10, 0x20, 0x30, 0x00];
const FIRST_RGBA: [u8; 4] = [0x30, 0x20, 0x10, 0xff];
const SECOND_PIXEL: [u8; 4] = [1, 2, 3, 0];
const SECOND_RGBA: [u8; 4] = [3, 2, 1, 255];
const BLACK: [u8; 4] = [0, 0, 0, 0];
const KEYBOARD_OPEN: u32 = 1;
const TABLET_OPEN: u32 = 4;
const KEY_A: f64 = 30.0;
const KEY_V: f64 = 47.0;
const BTN_LEFT: f64 = 272.0;
const ELEMENT_WIDTH: f64 = 80.0;
const ELEMENT_HEIGHT: f64 = 40.0;
const FRACTION_X: f64 = (4.0 + 0.5) / 8.0;
const FRACTION_Y: f64 = (2.0 + 0.5) / 4.0;
const WHEEL_PIXELS: f64 = 100.0;
const SETTLED_WIDTH: u32 = 120;
const DPI: f64 = 96.0;
const SECOND_SLOT: usize = 1;
const SECOND_SEQUENCE: i32 = 2;

pub fn cases() -> Vec<Case> {
    vec![
        asynchronous(
            "posts nothing to the kernel worker before it says it is ready and then boots it",
            || with_desk(boots_after_ready),
        ),
        asynchronous(
            "shows what the worker reports and hides the boot panel once a picture is on the canvas",
            || with_desk(shows_progress_and_hides_the_panel),
        ),
        asynchronous("keeps showing the boot panel while the picture is black", || {
            with_desk(keeps_the_panel_for_a_black_picture)
        }),
        asynchronous(
            "writes a key press and release into the shared ring, prevents the default and kicks an idle worker",
            || with_desk(writes_a_key),
        ),
        asynchronous(
            "ignores a key the page does not know, a key while the keyboard is closed and a repeat",
            || with_desk(ignores_keys),
        ),
        asynchronous("holds the keys of a paste chord back until the paste event has been handled", || {
            with_desk(holds_the_paste_chord)
        }),
        asynchronous(
            "turns a pointer move into the centre of the picture pixel under it and sends the buttons",
            || with_desk(moves_the_pointer),
        ),
        asynchronous(
            "turns pixel wheel deltas into whole clicks and prevents the page from scrolling",
            || with_desk(turns_the_wheel),
        ),
        asynchronous("lets go of every held key when the window loses focus", || {
            with_desk(blur_releases_keys)
        }),
        asynchronous(
            "asks the worker for a frame after one was shown and shows the next published one",
            || with_desk(shows_the_next_frame),
        ),
        asynchronous("sends the size of the canvas to the worker once it settled", || {
            with_desk(sends_the_canvas_size)
        }),
        asynchronous("passes text from the desktop to the clipboard of the browser", || {
            with_desk(copies_to_the_browser)
        }),
        asynchronous(
            "sends pasted text to the desktop and holds the paste keys until it was answered",
            || with_desk(sends_pasted_text),
        ),
        asynchronous("starts the sound on the first click and not again on the second", || {
            with_desk(starts_the_sound_once)
        }),
        asynchronous("says why the machine stopped and offers to start again", || {
            with_desk(says_why_it_stopped)
        }),
        asynchronous("shows a boot failure with its reason", || with_desk(shows_a_boot_failure)),
    ]
}

fn pixel_is(desk: &Desk, wanted: [u8; 4]) -> bool {
    desk.canvas_pixel().is_ok_and(|pixel| pixel == wanted)
}

async fn shown(desk: &Desk) -> Result<(), String> {
    desk.shown(WIDTH, HEIGHT, FIRST_PIXEL).await?;
    until("the first frame on the canvas", || pixel_is(desk, FIRST_RGBA)).await
}

async fn focused_keyboard(desk: &Desk) -> Verdict {
    desk.deliver(&FromWorker::InputState(KEYBOARD_OPEN))?;
    until("the canvas to take the focus", || desk.is_focused()).await
}

async fn hidden_pointer(desk: &Desk) -> Verdict {
    desk.deliver(&FromWorker::InputState(TABLET_OPEN))?;
    until("the pointer to hide", || desk.pointer_is_hidden()).await
}

fn key_event(op: EvdevOp, first: f64, second: f64) -> [f64; 3] {
    [op.word(), first, second]
}

async fn boots_after_ready(desk: &Desk) -> Verdict {
    pause(SETTLE_MS).await;
    ensure_eq(&desk.posted_count(), &0, "the messages posted before the worker was ready")?;
    let spec = desk.booted().await?;
    let kernel = match spec.kernel {
        KernelSource::Bytes(handle) | KernelSource::Module(handle) => handle,
    };
    ensure(host_browser::abi::length_of(kernel) > 0, || "the kernel carries no bytes".to_owned())?;
    ensure_eq(
        &host_browser::abi::length_of(spec.shared),
        &u64::try_from(CONTROL_SIZE).unwrap_or_default(),
        "the control ring size",
    )?;
    let sound = spec.sound.ok_or("the boot message carries no sound ring")?;
    ensure_eq(
        &host_browser::abi::length_of(sound),
        &u64::try_from(RING_BYTES).unwrap_or_default(),
        "the sound ring size",
    )
}

async fn shows_progress_and_hides_the_panel(desk: &Desk) -> Verdict {
    desk.booted().await?;
    let memory = Progress::Memory { mib: 2048, requested_mib: 4096, failures: Vec::new() };
    desk.deliver(&FromWorker::Progress(memory))?;
    until("the memory step", || {
        text_of("boot-message").is_ok_and(|text| text == "Allocating 2048 MiB of memory")
    })
    .await?;
    desk.deliver(&FromWorker::Started { memory_mib: 1 })?;
    desk.deliver(&FromWorker::Display(Some(host_core::DisplayMode { width: WIDTH, height: HEIGHT })))?;
    let size = |name| js_failed(desk.canvas().get(name)).map(|value| value.number());
    ensure_eq(&size("width")?, &f64::from(WIDTH), "the canvas width")?;
    ensure_eq(&size("height")?, &f64::from(HEIGHT), "the canvas height")?;
    let frames = desk.frames(WIDTH, HEIGHT)?;
    frames.publish(2, 1, 8, 4, FIRST_PIXEL);
    until("the boot panel to hide", || is_hidden("boot").unwrap_or(false)).await?;
    ensure_eq(&desk.canvas_pixel()?, &FIRST_RGBA, "the pixel on the canvas")?;
    ensure_eq(&desk.word(ControlWord::FrameWant)?, &1, "the frame request")
}

async fn keeps_the_panel_for_a_black_picture(desk: &Desk) -> Verdict {
    desk.shown(WIDTH, HEIGHT, BLACK).await?;
    pause(SETTLE_MS).await;
    ensure_eq(&is_hidden("boot")?, &false, "the boot panel hidden")
}

async fn writes_a_key(desk: &Desk) -> Verdict {
    shown(desk).await?;
    focused_keyboard(desk).await?;
    desk.mark_idle()?;
    let prevented = key("keydown", "KeyA", &[])?;
    ensure(prevented, || "the key press was not prevented".to_owned())?;
    ensure_eq(
        &desk.events_written()?,
        &vec![key_event(EvdevOp::Key, KEY_A, 1.0)],
        "the events after the press",
    )?;
    until("the kick", || desk.count(&ToWorker::Kick) == 1).await?;
    key("keyup", "KeyA", &[])?;
    let wanted = vec![key_event(EvdevOp::Key, KEY_A, 1.0), key_event(EvdevOp::Key, KEY_A, 0.0)];
    ensure_eq(&desk.events_written()?, &wanted, "the events after the release")
}

async fn ignores_keys(desk: &Desk) -> Verdict {
    shown(desk).await?;
    key("keydown", "KeyA", &[])?;
    focused_keyboard(desk).await?;
    let unknown = key("keydown", "Unidentified", &[])?;
    ensure(!unknown, || "an unknown key was prevented".to_owned())?;
    key("keydown", "KeyA", &[])?;
    key("keydown", "KeyA", &[("repeat", 1.0)])?;
    ensure_eq(&desk.events_written()?, &vec![key_event(EvdevOp::Key, KEY_A, 1.0)], "the events written")
}

async fn holds_the_paste_chord(desk: &Desk) -> Verdict {
    shown(desk).await?;
    focused_keyboard(desk).await?;
    let paste = key("keydown", "KeyV", &[("ctrlKey", 1.0)])?;
    ensure(!paste, || "the paste chord was prevented".to_owned())?;
    ensure_eq(&desk.events_written()?, &Vec::new(), "the events written at once")?;
    until("the held key to be released", || desk.events_written().is_ok_and(|events| events.len() == 1))
        .await?;
    ensure_eq(&desk.events_written()?, &vec![key_event(EvdevOp::Key, KEY_V, 1.0)], "the released key")
}

fn pointer(desk: &Desk, kind: &str, x: f64, y: f64, buttons: f64) -> Result<bool, String> {
    let numbers = [("clientX", x), ("clientY", y), ("buttons", buttons), ("pointerId", 1.0)];
    fire(desk.canvas(), "PointerEvent", kind, &numbers, &[])
}

async fn moves_the_pointer(desk: &Desk) -> Verdict {
    shown(desk).await?;
    hidden_pointer(desk).await?;
    pointer(desk, "pointermove", ELEMENT_WIDTH / 2.0, ELEMENT_HEIGHT / 2.0, 1.0)?;
    let wanted = vec![
        key_event(EvdevOp::MoveTo, FRACTION_X, FRACTION_Y),
        key_event(EvdevOp::TabletButton, BTN_LEFT, 1.0),
    ];
    ensure_eq(&desk.events_written()?, &wanted, "the events after the move")?;
    pointer(desk, "pointerup", 1.0, 1.0, 0.0)?;
    let last = desk.events_written()?.last().copied();
    ensure_eq(&last, &Some(key_event(EvdevOp::TabletButton, BTN_LEFT, 0.0)), "the last event")
}

fn wheel(desk: &Desk) -> Result<bool, String> {
    fire(desk.canvas(), "WheelEvent", "wheel", &[("deltaY", WHEEL_PIXELS / 2.0), ("deltaMode", 0.0)], &[])
}

async fn turns_the_wheel(desk: &Desk) -> Verdict {
    shown(desk).await?;
    hidden_pointer(desk).await?;
    ensure(wheel(desk)?, || "the page was not stopped from scrolling".to_owned())?;
    ensure_eq(&desk.events_written()?, &Vec::new(), "the events after half a click")?;
    wheel(desk)?;
    ensure_eq(
        &desk.events_written()?,
        &vec![key_event(EvdevOp::TabletWheel, -1.0, 0.0)],
        "the events after a click",
    )
}

async fn blur_releases_keys(desk: &Desk) -> Verdict {
    shown(desk).await?;
    focused_keyboard(desk).await?;
    key("keydown", "KeyA", &[])?;
    let event = js_failed(js::construct_global("Event", &[Arg::from("blur")]))?;
    js_failed(js::GLOBAL.call("dispatchEvent", &[Arg::from(&event)]))?;
    let wanted = vec![key_event(EvdevOp::Key, KEY_A, 1.0), key_event(EvdevOp::Key, KEY_A, 0.0)];
    ensure_eq(&desk.events_written()?, &wanted, "the events after the blur")
}

async fn shows_the_next_frame(desk: &Desk) -> Verdict {
    desk.booted().await?;
    desk.deliver(&FromWorker::Started { memory_mib: 1 })?;
    desk.deliver(&FromWorker::Display(Some(host_core::DisplayMode { width: WIDTH, height: HEIGHT })))?;
    let frames = desk.frames(WIDTH, HEIGHT)?;
    frames.publish(2, 1, 8, 4, FIRST_PIXEL);
    until("the first frame", || pixel_is(desk, FIRST_RGBA)).await?;
    frames.publish(SECOND_SLOT, SECOND_SEQUENCE, 8, 4, SECOND_PIXEL);
    until("the second frame", || pixel_is(desk, SECOND_RGBA)).await?;
    ensure_eq(&desk.word(ControlWord::FrameWant)?, &1, "the frame request")
}

async fn sends_the_canvas_size(desk: &Desk) -> Verdict {
    shown(desk).await?;
    js_failed(js_failed(desk.canvas().get("style"))?.set("width", "120px"))?;
    until("the display size message", || !desk.display_sizes().is_empty()).await?;
    let wanted = SizeRequest { width: SETTLED_WIDTH, height: 40, dpi: Some(DPI) };
    let sent = desk.display_sizes().last().cloned();
    let matches = matches!(&sent, Some(ToWorker::DisplaySize { size, .. }) if *size == wanted);
    ensure(matches, || format!("the display size message was {sent:?}, wanted {wanted:?}"))
}

fn clipboard_writes(written: &Rc<RefCell<Vec<String>>>) -> Result<Value, String> {
    let written = Rc::clone(written);
    let tag = on(move |event| {
        written.borrow_mut().push(event.value().text());
        if let Ok(done) = js::global("Promise").call("resolve", &[]) {
            answer(done);
        }
    });
    let clipboard = js_failed(js::object())?;
    js_failed(clipboard.set("writeText", &js::callback(tag, false, 0)))?;
    Ok(clipboard)
}

fn define_clipboard(clipboard: &Value) -> Result<(), String> {
    let navigator = js::global("navigator");
    let descriptor = js_failed(js::object())?;
    js_failed(descriptor.set("configurable", true))?;
    js_failed(descriptor.set("value", clipboard))?;
    let arguments = [Arg::from(navigator), Arg::from("clipboard"), Arg::from(&descriptor)];
    js_failed(js::global("Object").call("defineProperty", &arguments)).map(drop)
}

fn remove_clipboard() -> Result<(), String> {
    let arguments = [Arg::from(js::global("navigator")), Arg::from("clipboard")];
    js_failed(js::global("Reflect").call("deleteProperty", &arguments)).map(drop)
}

async fn copies_to_the_browser(desk: &Desk) -> Verdict {
    let written = Rc::new(RefCell::new(Vec::new()));
    define_clipboard(&clipboard_writes(&written)?)?;
    let verdict = copied(desk, &written).await;
    remove_clipboard()?;
    verdict
}

async fn copied(desk: &Desk, written: &Rc<RefCell<Vec<String>>>) -> Verdict {
    shown(desk).await?;
    desk.deliver(&FromWorker::ClipboardText("from the desktop".to_owned()))?;
    until("the clipboard write", || written.borrow().len() == 1).await?;
    ensure_eq(&*written.borrow(), &vec!["from the desktop".to_owned()], "the texts written")
}

fn paste_event(text: &str) -> Result<bool, String> {
    let data = js_failed(js::construct_global("DataTransfer", &[]))?;
    js_failed(data.call("setData", &[Arg::from("text/plain"), Arg::from(text)]))?;
    let options = crate::desk::init(&[], &[])?;
    js_failed(options.set("clipboardData", &data))?;
    let event =
        js_failed(js::construct_global("ClipboardEvent", &[Arg::from("paste"), Arg::from(&options)]))?;
    js_failed(js::global("document").call("dispatchEvent", &[Arg::from(&event)]))?;
    Ok(js_failed(event.get("defaultPrevented"))?.truthy())
}

async fn sends_pasted_text(desk: &Desk) -> Verdict {
    shown(desk).await?;
    ensure(paste_event("pasted")?, || "the paste was not prevented".to_owned())?;
    until("the clipboard message", || !desk.clipboard_posts().is_empty()).await?;
    let (id, text) = desk.clipboard_posts().remove(0);
    ensure_eq(&text, &"pasted".to_owned(), "the text sent")?;
    desk.deliver(&FromWorker::ClipboardSent { id, error: String::new() })
}

async fn starts_the_sound_once(desk: &Desk) -> Verdict {
    forget_audio();
    shown(desk).await?;
    pointer(desk, "pointerdown", 1.0, 1.0, 0.0)?;
    pointer(desk, "pointerdown", 1.0, 1.0, 0.0)?;
    ensure_eq(
        &audio_rates(),
        &vec![f64::from(SOUND_RING_RATE_HZ)],
        "the sample rates of the contexts created",
    )
}

async fn says_why_it_stopped(desk: &Desk) -> Verdict {
    shown(desk).await?;
    let exit = ExitInfo { code: 255, reason: "out of memory".to_owned(), kind: ExitKind::Fatal };
    desk.deliver(&FromWorker::Exit(exit))?;
    let said = || text_of("boot-message").is_ok_and(|text| text == "The desktop stopped: out of memory");
    until("the exit message", said).await?;
    let state = js_failed(js_failed(element("boot")?.get("dataset"))?.get("state"))?.text();
    ensure_eq(&state, &"failed".to_owned(), "the state of the boot panel")?;
    ensure_eq(&is_hidden("boot-action")?, &false, "the action hidden")?;
    ensure_eq(&text_of("boot-action")?, &"Start again".to_owned(), "the action label")?;
    ensure(desk.terminated(), || "the worker was not terminated".to_owned())
}

async fn shows_a_boot_failure(desk: &Desk) -> Verdict {
    desk.booted().await?;
    let failure =
        FromWorker::BootError { stage: BootStage::Memory, message: "no memory for the machine".to_owned() };
    desk.deliver(&failure)?;
    until("the failure message", || {
        text_of("boot-message").is_ok_and(|text| text == "The desktop could not start.")
    })
    .await?;
    ensure_eq(&text_of("boot-details")?, &"no memory for the machine".to_owned(), "the details")
}

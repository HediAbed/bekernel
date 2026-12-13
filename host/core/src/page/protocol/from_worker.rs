use super::{DecodeError, Decoder, Encoder, NO_OBJECT, Shape, Wire};
use crate::{DisplayMode, ExitKind, Handle};

const KIND_READY: u32 = 0;
const KIND_OUTPUT: u32 = 1;
const KIND_LOG: u32 = 2;
const KIND_PROGRESS: u32 = 3;
const KIND_STARTED: u32 = 4;
const KIND_BOOT_ERROR: u32 = 5;
const KIND_DISK_ERROR: u32 = 7;
const KIND_DISPLAY: u32 = 8;
const KIND_INPUT_STATE: u32 = 9;
const KIND_FRAME_BUFFER: u32 = 10;
const KIND_CLIPBOARD_TEXT: u32 = 11;
const KIND_CLIPBOARD_SENT: u32 = 12;
const KIND_EXIT: u32 = 13;
const BUFFER_OBJECT: usize = 0;
const PROGRESS_WORKER: u8 = 0;
const PROGRESS_DOWNLOAD: u8 = 1;
const PROGRESS_COMPILE: u8 = 2;
const PROGRESS_COMPILED: u8 = 3;
const PROGRESS_MEMORY: u8 = 4;
const PROGRESS_INSTANTIATE: u8 = 5;
const PROGRESS_START: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootStage {
    Support,
    Download,
    Compile,
    Memory,
    Boot,
}

impl BootStage {
    const ALL: [Self; 5] = [Self::Support, Self::Download, Self::Compile, Self::Memory, Self::Boot];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Support => "support",
            Self::Download => "download",
            Self::Compile => "compile",
            Self::Memory => "memory",
            Self::Boot => "boot",
        }
    }

    fn from_code(code: u32) -> Result<Self, DecodeError> {
        Self::ALL.get(code as usize).copied().ok_or(DecodeError::Code(code, "boot stage"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    Worker,
    Download { loaded: u64, total: u64, done: bool },
    Compile,
    Compiled { ms: f64 },
    Memory { mib: u32, requested_mib: u32, failures: Vec<String> },
    Instantiate,
    Start,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitInfo {
    pub code: i32,
    pub reason: String,
    pub kind: ExitKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskFailure {
    pub index: u32,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FromWorker {
    Ready,
    Output(Vec<u8>),
    Log(String),
    Progress(Progress),
    Started { memory_mib: u32 },
    BootError { stage: BootStage, message: String },
    DiskError(DiskFailure),
    Display(Option<DisplayMode>),
    InputState(u32),
    FrameBuffer { buffer: Handle, capacity: u64 },
    ClipboardText(String),
    ClipboardSent { id: u32, error: String },
    Exit(ExitInfo),
}

fn encode_progress(progress: &Progress) -> Vec<u8> {
    let mut encoder = Encoder::default();
    match progress {
        Progress::Worker => encoder.byte(PROGRESS_WORKER),
        Progress::Download { loaded, total, done } => {
            encoder.byte(PROGRESS_DOWNLOAD).long(*loaded).long(*total).flag(*done)
        }
        Progress::Compile => encoder.byte(PROGRESS_COMPILE),
        Progress::Compiled { ms } => encoder.byte(PROGRESS_COMPILED).real(*ms),
        Progress::Memory { mib, requested_mib, failures } => {
            encoder.byte(PROGRESS_MEMORY).word(*mib).word(*requested_mib).texts(failures)
        }
        Progress::Instantiate => encoder.byte(PROGRESS_INSTANTIATE),
        Progress::Start => encoder.byte(PROGRESS_START),
    };
    encoder.finish()
}

fn decode_progress(bytes: &[u8]) -> Result<Progress, DecodeError> {
    let mut decoder = Decoder::new(bytes);
    match decoder.byte("progress stage")? {
        PROGRESS_WORKER => Ok(Progress::Worker),
        PROGRESS_DOWNLOAD => Ok(Progress::Download {
            loaded: decoder.long("loaded bytes")?,
            total: decoder.long("total bytes")?,
            done: decoder.flag("done flag")?,
        }),
        PROGRESS_COMPILE => Ok(Progress::Compile),
        PROGRESS_COMPILED => Ok(Progress::Compiled { ms: decoder.real("compile time")? }),
        PROGRESS_MEMORY => Ok(Progress::Memory {
            mib: decoder.word("memory")?,
            requested_mib: decoder.word("requested memory")?,
            failures: decoder.texts("memory failures")?,
        }),
        PROGRESS_INSTANTIATE => Ok(Progress::Instantiate),
        PROGRESS_START => Ok(Progress::Start),
        other => Err(DecodeError::Code(u32::from(other), "progress stage")),
    }
}

fn words_wire(kind: u32, fill: impl FnOnce(&mut Encoder)) -> Wire {
    let mut encoder = Encoder::default();
    fill(&mut encoder);
    Wire::plain(kind, encoder.finish())
}

impl FromWorker {
    #[must_use]
    pub const fn shape(kind: u32) -> Shape {
        match kind {
            KIND_FRAME_BUFFER => Shape { bytes: true, objects: BUFFER_OBJECT + 1 },
            KIND_READY => Shape { bytes: false, objects: 0 },
            _ => Shape { bytes: true, objects: 0 },
        }
    }

    #[must_use]
    pub fn encode(&self) -> Wire {
        match self {
            Self::Ready => Wire::plain(KIND_READY, Vec::new()),
            Self::Output(bytes) => Wire::plain(KIND_OUTPUT, bytes.clone()),
            Self::Log(text) => Wire::plain(KIND_LOG, text.as_bytes().to_vec()),
            Self::Progress(progress) => Wire::plain(KIND_PROGRESS, encode_progress(progress)),
            Self::Started { memory_mib } => words_wire(KIND_STARTED, |encoder| {
                encoder.word(*memory_mib);
            }),
            Self::BootError { stage, message } => words_wire(KIND_BOOT_ERROR, |encoder| {
                encoder.word(*stage as u32).text(message);
            }),
            Self::DiskError(failure) => words_wire(KIND_DISK_ERROR, |encoder| {
                encoder.word(failure.index).text(&failure.message);
            }),
            Self::Display(mode) => words_wire(KIND_DISPLAY, |encoder| {
                encoder.flag(mode.is_some());
                let mode = mode.unwrap_or(DisplayMode { width: 0, height: 0 });
                encoder.word(mode.width).word(mode.height);
            }),
            Self::InputState(mask) => words_wire(KIND_INPUT_STATE, |encoder| {
                encoder.word(*mask);
            }),
            Self::FrameBuffer { buffer, capacity } => {
                let mut wire = words_wire(KIND_FRAME_BUFFER, |encoder| {
                    encoder.long(*capacity);
                });
                wire.objects[BUFFER_OBJECT] = *buffer;
                wire
            }
            Self::ClipboardText(text) => Wire::plain(KIND_CLIPBOARD_TEXT, text.as_bytes().to_vec()),
            Self::ClipboardSent { id, error } => words_wire(KIND_CLIPBOARD_SENT, |encoder| {
                encoder.word(*id).text(error);
            }),
            Self::Exit(info) => words_wire(KIND_EXIT, |encoder| {
                encoder.signed(info.code).word(info.kind.code()).text(&info.reason);
            }),
        }
    }

    pub fn decode(wire: &Wire) -> Result<Self, DecodeError> {
        let mut decoder = Decoder::new(&wire.bytes);
        let text = || String::from_utf8(wire.bytes.clone()).map_err(DecodeError::from);
        match wire.kind {
            KIND_READY => Ok(Self::Ready),
            KIND_OUTPUT => Ok(Self::Output(wire.bytes.clone())),
            KIND_LOG => Ok(Self::Log(text()?)),
            KIND_PROGRESS => Ok(Self::Progress(decode_progress(&wire.bytes)?)),
            KIND_STARTED => Ok(Self::Started { memory_mib: decoder.word("memory")? }),
            KIND_BOOT_ERROR => Ok(Self::BootError {
                stage: BootStage::from_code(decoder.word("boot stage")?)?,
                message: decoder.text("boot message")?,
            }),
            KIND_DISK_ERROR => Ok(Self::DiskError(DiskFailure {
                index: decoder.word("disk index")?,
                message: decoder.text("disk message")?,
            })),
            KIND_DISPLAY => {
                let shown = decoder.flag("mode flag")?;
                let mode =
                    DisplayMode { width: decoder.word("mode width")?, height: decoder.word("mode height")? };
                Ok(Self::Display(shown.then_some(mode)))
            }
            KIND_INPUT_STATE => Ok(Self::InputState(decoder.word("input mask")?)),
            KIND_FRAME_BUFFER => {
                let buffer = Some(wire.objects[BUFFER_OBJECT]).filter(|handle| *handle != NO_OBJECT);
                Ok(Self::FrameBuffer {
                    buffer: buffer.ok_or(DecodeError::Object(BUFFER_OBJECT))?,
                    capacity: decoder.long("frame capacity")?,
                })
            }
            KIND_CLIPBOARD_TEXT => Ok(Self::ClipboardText(text()?)),
            KIND_CLIPBOARD_SENT => Ok(Self::ClipboardSent {
                id: decoder.word("clipboard id")?,
                error: decoder.text("clipboard error")?,
            }),
            KIND_EXIT => {
                let code = decoder.signed("exit code")?;
                let kind_code = decoder.word("exit kind")?;
                let kind = ExitKind::from_code(kind_code).ok_or(DecodeError::Code(kind_code, "exit kind"))?;
                Ok(Self::Exit(ExitInfo { code, reason: decoder.text("exit reason")?, kind }))
            }
            other => Err(DecodeError::Kind(other)),
        }
    }
}

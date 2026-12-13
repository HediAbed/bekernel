use super::{DecodeError, Decoder, Encoder, MAX_OBJECTS, Shape, Wire};
use crate::Handle;

const KIND_BOOT: u32 = 0;
const KIND_SYNC: u32 = 1;
const KIND_DISPLAY_SIZE: u32 = 2;
const KIND_KICK: u32 = 3;
const KIND_CLIPBOARD: u32 = 4;
const KIND_JIT_STATS: u32 = 5;
const KERNEL_OBJECT: usize = 0;
const SHARED_OBJECT: usize = 1;
const CONSOLE_OBJECT: usize = 2;
const SOUND_OBJECT: usize = 3;
const KERNEL_BYTES_TRANSFER: u32 = 1 << KERNEL_OBJECT;
const DISK_HTTP: u8 = 0;
const DISK_DATA: u8 = 1;
const KERNEL_MODULE: u8 = 0;
const KERNEL_BYTES: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelSource {
    Module(Handle),
    Bytes(Handle),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskSpec {
    Http { url: String, size: u64 },
    Data { name: String, version: String, size: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SizeRequest {
    pub width: u32,
    pub height: u32,
    pub dpi: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BootSpec {
    pub kernel: KernelSource,
    pub layers: Vec<DiskSpec>,
    pub disks: Vec<DiskSpec>,
    pub net_servers: Option<Vec<String>>,
    pub memory_mib: u32,
    pub fallback_mib: Vec<u32>,
    pub cpus: u32,
    pub display: Option<SizeRequest>,
    pub shared: Handle,
    pub console: Option<Handle>,
    pub sound: Option<Handle>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToWorker {
    Boot(Box<BootSpec>),
    Sync,
    DisplaySize { size: SizeRequest, hotplug: bool },
    Kick,
    Clipboard { id: u32, text: String },
    JitStats,
}

fn put_disk(encoder: &mut Encoder, disk: &DiskSpec) {
    match disk {
        DiskSpec::Http { url, size } => encoder.byte(DISK_HTTP).text(url).long(*size),
        DiskSpec::Data { name, version, size } => {
            encoder.byte(DISK_DATA).text(name).text(version).long(*size)
        }
    };
}

fn put_disks(encoder: &mut Encoder, disks: &[DiskSpec]) {
    encoder.word(u32::try_from(disks.len()).unwrap_or(u32::MAX));
    for disk in disks {
        put_disk(encoder, disk);
    }
}

fn read_disk(decoder: &mut Decoder<'_>) -> Result<DiskSpec, DecodeError> {
    match decoder.byte("disk kind")? {
        DISK_HTTP => Ok(DiskSpec::Http { url: decoder.text("disk url")?, size: decoder.long("disk size")? }),
        DISK_DATA => Ok(DiskSpec::Data {
            name: decoder.text("disk name")?,
            version: decoder.text("disk version")?,
            size: decoder.long("disk size")?,
        }),
        other => Err(DecodeError::Code(u32::from(other), "disk kind")),
    }
}

fn read_disks(decoder: &mut Decoder<'_>) -> Result<Vec<DiskSpec>, DecodeError> {
    let count = decoder.word("disk count")?;
    (0..count).map(|_| read_disk(decoder)).collect()
}

fn put_size(encoder: &mut Encoder, size: SizeRequest) {
    encoder.word(size.width).word(size.height).optional_real(size.dpi);
}

fn read_size(decoder: &mut Decoder<'_>) -> Result<SizeRequest, DecodeError> {
    Ok(SizeRequest {
        width: decoder.word("display width")?,
        height: decoder.word("display height")?,
        dpi: decoder.optional_real("display dpi")?,
    })
}

fn encode_boot(spec: &BootSpec) -> Wire {
    let mut encoder = Encoder::default();
    let (kernel_kind, kernel_object) = match spec.kernel {
        KernelSource::Module(handle) => (KERNEL_MODULE, handle),
        KernelSource::Bytes(handle) => (KERNEL_BYTES, handle),
    };
    encoder.byte(kernel_kind);
    put_disks(&mut encoder, &spec.layers);
    put_disks(&mut encoder, &spec.disks);
    encoder.flag(spec.net_servers.is_some());
    encoder.texts(spec.net_servers.as_deref().unwrap_or_default());
    encoder.word(spec.memory_mib).words(&spec.fallback_mib).word(spec.cpus);
    encoder.flag(spec.display.is_some());
    put_size(&mut encoder, spec.display.unwrap_or(SizeRequest { width: 0, height: 0, dpi: None }));
    let mut wire = Wire::plain(KIND_BOOT, encoder.finish());
    wire.objects[KERNEL_OBJECT] = kernel_object;
    wire.objects[SHARED_OBJECT] = spec.shared;
    wire.objects[CONSOLE_OBJECT] = spec.console.unwrap_or(super::NO_OBJECT);
    wire.objects[SOUND_OBJECT] = spec.sound.unwrap_or(super::NO_OBJECT);
    if kernel_kind == KERNEL_BYTES {
        wire.transfer = KERNEL_BYTES_TRANSFER;
    }
    wire
}

fn decode_boot(wire: &Wire) -> Result<ToWorker, DecodeError> {
    let mut decoder = Decoder::new(&wire.bytes);
    let kernel_object = wire.object(KERNEL_OBJECT)?;
    let kernel = match decoder.byte("kernel kind")? {
        KERNEL_MODULE => KernelSource::Module(kernel_object),
        KERNEL_BYTES => KernelSource::Bytes(kernel_object),
        other => return Err(DecodeError::Code(u32::from(other), "kernel kind")),
    };
    let layers = read_disks(&mut decoder)?;
    let disks = read_disks(&mut decoder)?;
    let has_net = decoder.flag("network flag")?;
    let servers = decoder.texts("network servers")?;
    let memory_mib = decoder.word("memory")?;
    let fallback_mib = decoder.words("memory fallbacks")?;
    let cpus = decoder.word("cpus")?;
    let has_display = decoder.flag("display flag")?;
    let size = read_size(&mut decoder)?;
    let optional = |index: usize| Some(wire.objects[index]).filter(|handle| *handle != super::NO_OBJECT);
    Ok(ToWorker::Boot(Box::new(BootSpec {
        kernel,
        layers,
        disks,
        net_servers: has_net.then_some(servers),
        memory_mib,
        fallback_mib,
        cpus,
        display: has_display.then_some(size),
        shared: wire.object(SHARED_OBJECT)?,
        console: optional(CONSOLE_OBJECT),
        sound: optional(SOUND_OBJECT),
    })))
}

impl ToWorker {
    #[must_use]
    pub const fn shape(kind: u32) -> Shape {
        match kind {
            KIND_BOOT => Shape { bytes: true, objects: MAX_OBJECTS },
            KIND_KICK | KIND_SYNC | KIND_JIT_STATS => Shape { bytes: false, objects: 0 },
            _ => Shape { bytes: true, objects: 0 },
        }
    }

    #[must_use]
    pub fn encode(&self) -> Wire {
        match self {
            Self::Boot(spec) => encode_boot(spec),
            Self::Sync => Wire::plain(KIND_SYNC, Vec::new()),
            Self::DisplaySize { size, hotplug } => {
                let mut encoder = Encoder::default();
                put_size(&mut encoder, *size);
                encoder.flag(*hotplug);
                Wire::plain(KIND_DISPLAY_SIZE, encoder.finish())
            }
            Self::Kick => Wire::plain(KIND_KICK, Vec::new()),
            Self::JitStats => Wire::plain(KIND_JIT_STATS, Vec::new()),
            Self::Clipboard { id, text } => {
                let mut encoder = Encoder::default();
                encoder.word(*id).text(text);
                Wire::plain(KIND_CLIPBOARD, encoder.finish())
            }
        }
    }

    pub fn decode(wire: &Wire) -> Result<Self, DecodeError> {
        let mut decoder = Decoder::new(&wire.bytes);
        match wire.kind {
            KIND_BOOT => decode_boot(wire),
            KIND_SYNC => Ok(Self::Sync),
            KIND_DISPLAY_SIZE => {
                Ok(Self::DisplaySize { size: read_size(&mut decoder)?, hotplug: decoder.flag("hotplug")? })
            }
            KIND_KICK => Ok(Self::Kick),
            KIND_JIT_STATS => Ok(Self::JitStats),
            KIND_CLIPBOARD => Ok(Self::Clipboard {
                id: decoder.word("clipboard id")?,
                text: decoder.text("clipboard text")?,
            }),
            other => Err(DecodeError::Kind(other)),
        }
    }
}

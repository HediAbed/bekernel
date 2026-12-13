use std::rc::Rc;

use super::error::DiskError;
use super::header::BLOCK_BYTES;
use super::kwsparse::{KwsparseImage, decode};
use super::memory::MemoryDisk;
use super::opfs::{ErrorSink, OpfsDisk, OpfsOptions};
use super::set::Disk;
use crate::handle::Handle;
use crate::platform::{Env, Support};

const BYTES_PER_GIB: f64 = 1_073_741_824.0;
const IDENTITY_SIZE: &str = " size=";
const IDENTITY_BLOCK: &str = " bs=";
const ROOT_DIRECTORY: &str = "kwdisk";
const DISK_NAME_PREFIX: &str = "kwdisk:";

#[derive(Debug)]
pub struct DataDiskRequest {
    pub template: Vec<u8>,
    pub name: String,
    pub version: String,
    pub size: u64,
}

pub fn identity_of(name: &str, version: &str, size: u64) -> String {
    format!("{name}-{version}{IDENTITY_SIZE}{size}{IDENTITY_BLOCK}{BLOCK_BYTES}")
}

pub fn identity_size(identity: &str, name: &str, version: &str) -> Option<u64> {
    let (rest, block_bytes) = identity.rsplit_once(IDENTITY_BLOCK)?;
    let (identified, size) = rest.rsplit_once(IDENTITY_SIZE)?;
    let numeric = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !numeric(size) || !numeric(block_bytes) {
        return None;
    }
    let matches =
        identified == format!("{name}-{version}") && block_bytes.parse::<usize>().ok() == Some(BLOCK_BYTES);
    if matches { size.parse().ok() } else { None }
}

fn gibibytes(bytes: u64) -> f64 {
    #[expect(clippy::cast_precision_loss)]
    let wide = bytes as f64;
    wide / BYTES_PER_GIB
}

fn decode_template(bytes: Vec<u8>) -> Result<KwsparseImage, DiskError> {
    let image = decode(bytes)?;
    if image.block_size != BLOCK_BYTES {
        return Err(DiskError::TemplateBlockSize { block_size: image.block_size, wanted: BLOCK_BYTES });
    }
    Ok(image)
}

fn wanted_size(template: &KwsparseImage, size: u64) -> u64 {
    template.size.max(size / BLOCK_BYTES as u64 * BLOCK_BYTES as u64)
}

async fn disk_directory(env: &Env, id: &str) -> Result<Handle, DiskError> {
    let unavailable = |reason: &str| DiskError::Unavailable(reason.to_owned());
    match env.files.support() {
        Support::Available => {}
        Support::NoStorage => {
            return Err(unavailable("the browser does not support OPFS (navigator.storage.getDirectory)"));
        }
        Support::InsecureContext => {
            return Err(unavailable("OPFS requires a secure context (HTTPS or localhost)"));
        }
        Support::NotDedicatedWorker => {
            return Err(unavailable("an OPFS disk requires a dedicated worker (FileSystemSyncAccessHandle)"));
        }
    }
    let root = env.files.root().await.map_err(|error| {
        unavailable(&format!("the browser refused OPFS ({}: {})", error.name, error.message))
    })?;
    let disks = env.files.child(root, ROOT_DIRECTORY).await?;
    Ok(env.files.child(disks, id).await?)
}

async fn prepare(
    env: &Env,
    disk: &OpfsDisk,
    template: &KwsparseImage,
    request: &DataDiskRequest,
    wanted: u64,
) -> Result<(), DiskError> {
    let (name, version) = (&request.name, &request.version);
    let id = format!("{name}-{version}");
    let expected = identity_of(name, version, wanted);
    if !disk.is_complete() {
        if let Some(header) = disk.header() {
            let origin = header.origin.as_deref().unwrap_or("a format");
            env.runtime.log(&format!(
                "[host] user disk: OPFS {ROOT_DIRECTORY}/{id} was incomplete ({origin}) and was created again from the template"
            ));
        }
        disk.format(&expected, wanted, Some(template), "template").await?;
        env.runtime.log(&format!(
            "[host] user disk: created from the template ({} blocks) in OPFS {ROOT_DIRECTORY}/{id}",
            template.indices.len()
        ));
        return Ok(());
    }
    let identity = disk.identity().unwrap_or_default();
    let saved = identity_size(&identity, name, version).filter(|saved| *saved == disk.size());
    let Some(saved) = saved else {
        return Err(DiskError::DataFormat(format!(
            "the saved user disk is \"{identity}\", expected \"{expected}\". It was not changed"
        )));
    };
    if wanted > saved {
        disk.grow(wanted, &expected)?;
        env.runtime.log(&format!(
            "[host] user disk: the size was increased from {} GiB to {} GiB (Linux resizes the file system at startup)",
            gibibytes(saved),
            gibibytes(wanted)
        ));
    }
    Ok(())
}

async fn open_persistent(
    env: &Env,
    template: &KwsparseImage,
    request: &DataDiskRequest,
    wanted: u64,
    on_error: ErrorSink,
) -> Result<OpfsDisk, DiskError> {
    let id = format!("{}-{}", request.name, request.version);
    let directory = disk_directory(env, &id).await?;
    let disk =
        OpfsDisk::open(env, directory, OpfsOptions::new(format!("{DISK_NAME_PREFIX}{id}"), on_error)).await?;
    match prepare(env, &disk, template, request, wanted).await {
        Ok(()) => Ok(disk),
        Err(error) => {
            disk.close();
            Err(error)
        }
    }
}

fn memory_notice(error: &DiskError) -> String {
    if error.is_known_notice() {
        error.to_string()
    } else {
        format!("OPFS failed ({}: {error})", error.name())
    }
}

pub async fn open_data_disk(
    env: &Env,
    mut request: DataDiskRequest,
    on_error: ErrorSink,
) -> Result<Disk, DiskError> {
    let template = decode_template(std::mem::take(&mut request.template))?;
    let wanted = wanted_size(&template, request.size);
    match open_persistent(env, &template, &request, wanted, on_error).await {
        Ok(disk) => Ok(Disk::Opfs(disk)),
        Err(failure) => {
            env.runtime.log(&format!("[host] user disk: could not be opened: {}: {failure}", failure.name()));
            env.runtime.log(&format!(
                "[host] user disk: {}. A temporary disk in memory is used, and changes are not saved",
                memory_notice(&failure)
            ));
            Ok(Disk::Memory(MemoryDisk::new(Rc::clone(&env.guest), &template, wanted)))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::disk::header::{HEADER_SLOT_BYTES, decode_header, encode_slot, slot_offset};
    use crate::disk::segment::Segment;
    use crate::disk::set::Call;
    use crate::platform::Support;
    use crate::tests::{Fake, finished};
    use device_block::Operation;

    const BLOCKS: u64 = 4;
    const IMAGE_BYTES: u64 = BLOCKS * 4096;
    const WANTED: u64 = 64 * 1024 * 1024;
    const GIB: u64 = 1_073_741_824;
    const GUEST_BYTES: usize = 1 << 16;
    const TARGET: u64 = 8192;

    fn template(block_size: u32) -> Vec<u8> {
        let mut bytes = b"KWSPARS1".to_vec();
        bytes.extend_from_slice(&IMAGE_BYTES.to_le_bytes());
        bytes.extend_from_slice(&block_size.to_le_bytes());
        bytes.extend_from_slice(&2_u32.to_le_bytes());
        for block in [0_u64, 2] {
            bytes.extend_from_slice(&block.to_le_bytes());
        }
        bytes.extend(std::iter::repeat_n(0x11, block_size as usize));
        bytes.extend(std::iter::repeat_n(0x22, block_size as usize));
        bytes
    }

    fn request(size: u64) -> DataDiskRequest {
        DataDiskRequest {
            template: template(4096),
            name: "bekernel".to_owned(),
            version: "v3".to_owned(),
            size,
        }
    }

    fn sink() -> (ErrorSink, Rc<RefCell<Vec<String>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let target = Rc::clone(&seen);
        (Rc::new(move |error: &DiskError| target.borrow_mut().push(error.to_string())), seen)
    }

    fn open(fake: &Rc<Fake>, request: DataDiskRequest) -> Result<Rc<Disk>, DiskError> {
        let env = fake.env();
        let (on_error, _) = sink();
        finished(&env.clone(), async move { open_data_disk(&env, request, on_error).await }).map(Rc::new)
    }

    fn perform(fake: &Rc<Fake>, disk: &Rc<Disk>, call: Call) -> Result<(), DiskError> {
        let disk = Rc::clone(disk);
        finished(&fake.env(), async move { disk.perform(&call).await })
    }

    fn read(fake: &Rc<Fake>, disk: &Rc<Disk>, offset: u64, length: usize) -> Vec<u8> {
        let call = Call {
            operation: Operation::Read,
            offset,
            bytes: length as u64,
            segments: vec![Segment { address: TARGET, length }],
        };
        perform(fake, disk, call).unwrap();
        fake.guest.borrow()[usize::try_from(TARGET).unwrap()..][..length].to_vec()
    }

    #[test]
    fn identities_round_trip_and_only_this_name_version_and_block_size_are_recognised() {
        let identity = identity_of("bekernel", "v3", GIB);
        assert_eq!(identity, "bekernel-v3 size=1073741824 bs=4096");
        assert_eq!(identity_size(&identity, "bekernel", "v3"), Some(GIB));
        assert_eq!(identity_size(&identity, "bekernel", "v4"), None);
        assert_eq!(identity_size(&identity, "other", "v3"), None);
        assert_eq!(identity_size("bekernel-v3 size=1 bs=512", "bekernel", "v3"), None);
        assert_eq!(identity_size("bekernel-v3 size=x bs=4096", "bekernel", "v3"), None);
        assert_eq!(identity_size("bekernel-v3", "bekernel", "v3"), None);
    }

    #[test]
    fn the_first_open_makes_a_persistent_disk_from_the_template_and_says_so() {
        let fake = Fake::new(GUEST_BYTES);
        let disk = open(&fake, request(WANTED)).unwrap();
        assert!(matches!(*disk, Disk::Opfs(_)));
        assert_eq!(disk.facts().size, WANTED);
        assert!(
            fake.log_text().contains(
                "[host] user disk: created from the template (2 blocks) in OPFS kwdisk/bekernel-v3"
            )
        );
        assert_eq!(read(&fake, &disk, 0, 4096), [0x11; 4096]);
        assert_eq!(read(&fake, &disk, 4096, 4096), [0; 4096]);
        assert_eq!(read(&fake, &disk, 2 * 4096, 4096), [0x22; 4096]);
        let saved = decode_header(&fake.file("meta").unwrap()).unwrap();
        assert_eq!(saved.identity, identity_of("bekernel", "v3", WANTED));
    }

    #[test]
    fn a_smaller_request_than_the_template_gives_the_size_of_the_template() {
        let fake = Fake::new(GUEST_BYTES);
        let disk = open(&fake, request(4096)).unwrap();
        assert_eq!(disk.facts().size, IMAGE_BYTES);
    }

    #[test]
    fn a_saved_disk_is_opened_as_it_is_and_keeps_what_the_guest_wrote() {
        let fake = Fake::new(GUEST_BYTES);
        let first = open(&fake, request(WANTED)).unwrap();
        let call = Call {
            operation: Operation::Write,
            offset: 4096,
            bytes: 8,
            segments: vec![Segment { address: TARGET, length: 8 }],
        };
        fake.guest.borrow_mut()[usize::try_from(TARGET).unwrap()..][..8].copy_from_slice(b"survives");
        perform(&fake, &first, call).unwrap();
        first.close();
        fake.logs.borrow_mut().clear();
        let second = open(&fake, request(WANTED)).unwrap();
        assert_eq!(&read(&fake, &second, 4096, 8), b"survives");
        assert!(!fake.log_text().contains("created from the template"));
    }

    #[test]
    fn a_larger_request_grows_the_saved_disk_and_says_by_how_much() {
        let fake = Fake::new(GUEST_BYTES);
        let first = open(&fake, request(GIB)).unwrap();
        first.close();
        let grown = open(&fake, request(2 * GIB)).unwrap();
        assert_eq!(grown.facts().size, 2 * GIB);
        assert!(fake.log_text().contains(
            "[host] user disk: the size was increased from 1 GiB to 2 GiB (Linux resizes the file system at startup)"
        ));
        let saved = decode_header(&fake.file("meta").unwrap()).unwrap();
        assert_eq!(saved.identity, identity_of("bekernel", "v3", 2 * GIB));
    }

    #[test]
    fn a_saved_disk_of_another_identity_is_left_untouched_and_the_tab_gets_a_memory_disk() {
        let fake = Fake::new(GUEST_BYTES);
        let first = open(&fake, request(GIB)).unwrap();
        first.close();
        let before = fake.file("meta").unwrap();
        let mut header = decode_header(&before).unwrap();
        header.identity = "other-v9 size=1073741824 bs=4096".to_owned();
        header.seq += 1;
        let mut meta = before.clone();
        let at = usize::try_from(slot_offset(header.seq)).unwrap();
        meta[at..at + HEADER_SLOT_BYTES].copy_from_slice(&encode_slot(&header).unwrap());
        fake.put_file("meta", meta.clone());
        fake.logs.borrow_mut().clear();
        let disk = open(&fake, request(GIB)).unwrap();
        assert!(matches!(*disk, Disk::Memory(_)));
        assert_eq!(fake.file("meta").unwrap(), meta);
        let text = fake.log_text();
        assert!(text.contains("[host] user disk: could not be opened: DataDiskFormatError: the saved user disk is \"other-v9 size=1073741824 bs=4096\", expected \"bekernel-v3 size=1073741824 bs=4096\". It was not changed"));
        assert!(
            text.contains(
                "It was not changed. A temporary disk in memory is used, and changes are not saved"
            )
        );
        assert_eq!(fake.open_count(), 0);
    }

    #[test]
    fn a_format_that_was_cut_off_is_made_again_from_the_template() {
        let fake = Fake::new(GUEST_BYTES);
        let first = open(&fake, request(GIB)).unwrap();
        first.close();
        let mut header = decode_header(&fake.file("meta").unwrap()).unwrap();
        header.complete = false;
        header.seq += 1;
        let mut meta = fake.file("meta").unwrap();
        let at = usize::try_from(slot_offset(header.seq)).unwrap();
        meta[at..at + HEADER_SLOT_BYTES].copy_from_slice(&encode_slot(&header).unwrap());
        fake.put_file("meta", meta);
        fake.put_file("e5", vec![1; 10]);
        fake.logs.borrow_mut().clear();
        let disk = open(&fake, request(GIB)).unwrap();
        assert!(matches!(*disk, Disk::Opfs(_)));
        let text = fake.log_text();
        assert!(text.contains("[host] user disk: OPFS kwdisk/bekernel-v3 was incomplete (template) and was created again from the template"));
        assert!(text.contains("created from the template"));
        assert_eq!(fake.file("e5"), None);
    }

    #[test]
    fn a_page_that_cannot_use_opfs_says_why_and_gets_a_memory_disk_with_the_template() {
        let cases = [
            (Support::NoStorage, "the browser does not support OPFS (navigator.storage.getDirectory)"),
            (Support::InsecureContext, "OPFS requires a secure context (HTTPS or localhost)"),
            (
                Support::NotDedicatedWorker,
                "an OPFS disk requires a dedicated worker (FileSystemSyncAccessHandle)",
            ),
        ];
        for (support, reason) in cases {
            let fake = Fake::new(GUEST_BYTES);
            fake.support.set(support);
            let disk = open(&fake, request(WANTED)).unwrap();
            assert!(matches!(*disk, Disk::Memory(_)));
            assert_eq!(disk.facts().size, WANTED);
            let text = fake.log_text();
            assert!(
                text.contains(&format!(
                    "[host] user disk: could not be opened: OpfsUnavailableError: {reason}"
                )),
                "{text}"
            );
            assert!(text.contains(&format!(
                "[host] user disk: {reason}. A temporary disk in memory is used, and changes are not saved"
            )));
            assert_eq!(read(&fake, &disk, 0, 4096), [0x11; 4096]);
            assert_eq!(read(&fake, &disk, 2 * 4096, 4096), [0x22; 4096]);
        }
    }

    #[test]
    fn a_browser_that_refuses_the_storage_root_is_reported_as_unavailable_with_its_reason() {
        let fake = Fake::new(GUEST_BYTES);
        fake.fail_root.set(true);
        let disk = open(&fake, request(WANTED)).unwrap();
        assert!(matches!(*disk, Disk::Memory(_)));
        assert!(
            fake.log_text().contains(
                "OpfsUnavailableError: the browser refused OPFS (SecurityError: storage is blocked)"
            )
        );
    }

    #[test]
    fn another_failure_is_reported_as_an_opfs_failure_in_the_notice() {
        let fake = Fake::new(GUEST_BYTES);
        fake.fail_writes.set(true);
        let disk = open(&fake, request(WANTED)).unwrap();
        assert!(matches!(*disk, Disk::Memory(_)));
        assert!(fake.log_text().contains("[host] user disk: OPFS failed (QuotaExceededError: the disk is full). A temporary disk in memory is used, and changes are not saved"));
    }

    #[test]
    fn a_disk_open_in_another_tab_gives_a_memory_disk_after_the_wait() {
        let fake = Fake::new(GUEST_BYTES);
        fake.put_file("meta", Vec::new());
        fake.busy.borrow_mut().insert("meta".to_owned());
        let env = fake.env();
        let (on_error, _) = sink();
        let opening = crate::tests::start(&env, {
            let env = env.clone();
            async move {
                open_data_disk(&env, request(WANTED), on_error)
                    .await
                    .map(|disk| matches!(disk, Disk::Memory(_)))
            }
        });
        for _ in 0..60 {
            fake.advance(100);
            env.executor.run();
        }
        assert!(opening.take().unwrap().unwrap());
        assert!(fake.log_text().contains(
            "kwdisk:bekernel-v3 is in use (open in another tab or worker). A temporary disk in memory is used"
        ));
    }

    #[test]
    fn a_template_with_another_block_size_stops_the_boot_instead_of_falling_back() {
        let fake = Fake::new(GUEST_BYTES);
        let wrong = DataDiskRequest { template: template(512), ..request(WANTED) };
        let error = open(&fake, wrong).unwrap_err().to_string();
        assert_eq!(error, "template of the user disk: the block size is 512, expected 4096");
        assert!(open(&fake, DataDiskRequest { template: b"nonsense".to_vec(), ..request(WANTED) }).is_err());
    }

    #[test]
    fn the_memory_disk_keeps_writes_and_zeroes_discarded_ranges() {
        let fake = Fake::new(GUEST_BYTES);
        fake.support.set(Support::NoStorage);
        let disk = open(&fake, request(WANTED)).unwrap();
        fake.guest.borrow_mut()[usize::try_from(TARGET).unwrap()..][..6000].fill(0x77);
        let write = Call {
            operation: Operation::Write,
            offset: 4000,
            bytes: 6000,
            segments: vec![Segment { address: TARGET, length: 6000 }],
        };
        let discard = Call { operation: Operation::Discard, offset: 0, bytes: 4096, segments: Vec::new() };
        let zeroes =
            Call { operation: Operation::WriteZeroes, offset: 4100, bytes: 100, segments: Vec::new() };
        let flush = Call { operation: Operation::Flush, offset: 0, bytes: 0, segments: Vec::new() };
        for call in [write, discard, zeroes, flush] {
            perform(&fake, &disk, call).unwrap();
        }
        let back = read(&fake, &disk, 3990, 6020);
        assert_eq!(back[..106], [0; 106]);
        assert_eq!(back[106..110], [0x77; 4]);
        assert_eq!(back[110..210], [0; 100]);
        assert_eq!(back[210..6010], [0x77; 5800]);
        assert_eq!(back[6010..], [0x22; 10]);
    }

    fn gzipped(bytes: &[u8]) -> Vec<u8> {
        let length = u16::try_from(bytes.len()).unwrap();
        let mut stream = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff, 1];
        stream.extend_from_slice(&length.to_le_bytes());
        stream.extend_from_slice(&(!length).to_le_bytes());
        stream.extend_from_slice(bytes);
        stream.extend_from_slice(&crate::checksum::crc32(bytes).to_le_bytes());
        stream.extend_from_slice(&u32::from(length).to_le_bytes());
        stream
    }

    #[test]
    fn a_gzipped_template_makes_the_same_disk_as_the_plain_one() {
        for support in [Support::Available, Support::NoStorage] {
            let fake = Fake::new(GUEST_BYTES);
            fake.support.set(support);
            let zipped = DataDiskRequest { template: gzipped(&template(4096)), ..request(WANTED) };
            let disk = open(&fake, zipped).unwrap();
            assert_eq!(disk.facts().size, WANTED);
            assert_eq!(read(&fake, &disk, 0, 4096), [0x11; 4096]);
            assert_eq!(read(&fake, &disk, 4096, 4096), [0; 4096]);
            assert_eq!(read(&fake, &disk, 2 * 4096, 4096), [0x22; 4096]);
        }
    }

    #[test]
    fn a_data_disk_offers_flush_discard_and_write_zeroes_and_is_writable() {
        use device_block::{FLAG_DISCARD, FLAG_FLUSH, FLAG_WRITE_ZEROES};
        for support in [Support::Available, Support::NoStorage] {
            let fake = Fake::new(GUEST_BYTES);
            fake.support.set(support);
            let disk = open(&fake, request(WANTED)).unwrap();
            let facts = disk.facts();
            assert_eq!(facts.flags, FLAG_FLUSH | FLAG_DISCARD | FLAG_WRITE_ZEROES);
            assert!(!facts.read_only);
        }
    }

    #[test]
    fn a_read_of_several_segments_fills_each_in_order() {
        let fake = Fake::new(GUEST_BYTES);
        fake.support.set(Support::NoStorage);
        let disk = open(&fake, request(WANTED)).unwrap();
        let second = TARGET + 8192;
        let call = Call {
            operation: Operation::Read,
            offset: 0,
            bytes: 1024,
            segments: vec![
                Segment { address: TARGET, length: 512 },
                Segment { address: second, length: 512 },
            ],
        };
        perform(&fake, &disk, call).unwrap();
        let guest = fake.guest.borrow();
        assert_eq!(guest[usize::try_from(TARGET).unwrap()..][..512], [0x11; 512]);
        assert_eq!(guest[usize::try_from(second).unwrap()..][..512], [0x11; 512]);
    }

    #[test]
    fn disks_are_numbered_in_the_order_they_were_reserved_whatever_the_order_they_finish_in() {
        let fake = Fake::new(GUEST_BYTES);
        fake.support.set(Support::NoStorage);
        let env = fake.env();
        let set = crate::disk::DiskSet::default();
        let (first, second) = (set.reserve().unwrap(), set.reserve().unwrap());
        let opened = |size: u64| {
            let env = env.clone();
            let (on_error, _) = sink();
            finished(&env.clone(), async move { open_data_disk(&env, request(size), on_error).await })
                .unwrap()
        };
        set.fill(second, opened(2 * WANTED));
        set.fill(first, opened(WANTED));
        assert_eq!(set.get(0).unwrap().facts().size, WANTED);
        assert_eq!(set.get(1).unwrap().facts().size, 2 * WANTED);
        assert!(set.get(2).is_none());
        let mut reserved = 2;
        while set.reserve().is_some() {
            reserved += 1;
        }
        assert_eq!(reserved, device_block::MAX_DEVICES);
    }
}

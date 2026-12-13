use std::cell::RefCell;
use std::rc::Rc;

use device_block::{FLAG_DISCARD, FLAG_FLUSH, FLAG_WRITE_ZEROES};
use host_browser::js::{self, Js, OWN_MEMORY};
use host_browser::{BrowserPlatform, Handle, abi, executor};
use host_core::{
    DataDiskRequest, Disk, DiskError, Env, Files, Guest, OpfsDisk, Segment, Support, open_data_disk,
};

use crate::harness::{Case, Run, asynchronous, ensure, ensure_eq, in_worker};

const BLOCK: usize = 4096;
const BLOCK_BYTES: u64 = 4096;
const TEMPLATE_PEEK: usize = 4;
const MIB: u64 = 1_048_576;
const EXTENT: u64 = 8 * MIB;
const TEMPLATE_BLOCKS: usize = 16;
const ROOT: &str = "kwdisk";
const MAGIC: &[u8] = b"KWOPFSH1";
const VERSION: &str = "v1";
const NAME_PREFIX: &str = "opfs-test-";
const PATTERN_PERIOD: usize = 251;
const GUEST_PAGES: u32 = 1;
const GUEST_AT: u64 = 4096;
const FIRST_FILL: u8 = 0x11;
const SECOND_FILL: u8 = 0x22;
const THIRD_FILL: u8 = 0x66;
const BUSY_WAIT_MS: f64 = 5000.0;
const KWSPARSE_MAGIC: &[u8] = b"KWSPARS1";
const FOUR_MIB: u64 = 4 * MIB;
const EIGHT_MIB: u64 = 8 * MIB;
const THIRTY_TWO_MIB: u64 = 32 * MIB;
const SECTOR: u64 = 512;
const ZEROED_SECTORS_IN: u64 = 8;

pub fn cases() -> Vec<Case> {
    vec![
        in_worker(asynchronous(
            "the worker the tests use is a dedicated worker, the only place OPFS disks work",
            dedicated,
        )),
        in_worker(asynchronous(
            "a data disk made from the template survives the machine that wrote it",
            persists,
        )),
        in_worker(asynchronous(
            "the files of a data disk have a stored layout: a header slot pair and extents of eight mebibytes",
            layout,
        )),
        in_worker(asynchronous("a data disk opened with a larger size grows and keeps its blocks", grows)),
        in_worker(asynchronous(
            "a data disk that stays open in another machine is waited for, then replaced by a memory disk with a notice",
            busy,
        )),
        in_worker(asynchronous(
            "a discard of a whole extent removes its file and a write of zeroes inside another zeroes only its bytes",
            discards,
        )),
    ]
}

fn template() -> Vec<u8> {
    let blocks = [(0_u64, FIRST_FILL), (2, SECOND_FILL)];
    let mut bytes = KWSPARSE_MAGIC.to_vec();
    bytes.extend_from_slice(&((TEMPLATE_BLOCKS * BLOCK) as u64).to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(BLOCK).unwrap_or_default().to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(blocks.len()).unwrap_or_default().to_le_bytes());
    for (index, _) in blocks {
        bytes.extend_from_slice(&index.to_le_bytes());
    }
    for (_, fill) in blocks {
        bytes.extend(std::iter::repeat_n(fill, BLOCK));
    }
    bytes
}

fn pattern(seed: usize) -> Vec<u8> {
    (0..BLOCK).map(|index| u8::try_from((index + seed) % PATTERN_PERIOD).unwrap_or_default()).collect()
}

fn fault(error: &js::Value) -> String {
    error.text()
}

struct Opened {
    env: Env,
    platform: Rc<BrowserPlatform>,
    disk: Disk,
    logs: Rc<RefCell<Vec<String>>>,
}

impl Opened {
    fn logs(&self) -> Vec<String> {
        self.logs.borrow().clone()
    }

    fn opfs(&self) -> Result<&OpfsDisk, String> {
        match &self.disk {
            Disk::Opfs(disk) => Ok(disk),
            _ => Err("the data disk is not an OPFS disk".to_owned()),
        }
    }

    async fn write(&self, offset: u64, bytes: &[u8]) -> Result<(), String> {
        self.platform.store(GUEST_AT, bytes);
        let segment = Segment { address: GUEST_AT, length: bytes.len() };
        self.opfs()?.write(offset, &[segment]).await.map_err(|error| error.to_string())
    }

    async fn read(&self, offset: u64, length: usize) -> Result<Vec<u8>, String> {
        let segment = Segment { address: GUEST_AT, length };
        self.opfs()?.read(offset, &[segment]).await.map_err(|error| error.to_string())?;
        let mut bytes = vec![0; length];
        self.platform.load(GUEST_AT, &mut bytes);
        Ok(bytes)
    }

    async fn flush(&self) -> Result<(), String> {
        self.opfs()?.flush().await.map_err(|error| error.to_string())
    }
}

async fn opened(name: &str, size: u64) -> Result<Opened, String> {
    let platform = Rc::new(BrowserPlatform::default());
    platform.attach_own(OWN_MEMORY);
    let guest = abi::new_memory(GUEST_PAGES, false).map_err(abi::error_message_of)?;
    platform.attach_guest(guest);
    let logs = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&logs);
    platform.attach_log(Rc::new(move |_, line| sink.borrow_mut().push(line.to_owned())));
    let env = Env::new(&platform, executor());
    let request =
        DataDiskRequest { template: template(), name: name.to_owned(), version: VERSION.to_owned(), size };
    let ignore: Rc<dyn Fn(&DiskError)> = Rc::new(|_| ());
    let disk = open_data_disk(&env, request, ignore).await.map_err(|error| error.to_string())?;
    Ok(Opened { env, platform, disk, logs })
}

fn unique() -> Result<String, String> {
    let id = js::global("crypto").call("randomUUID", &[]).map_err(|error| fault(&error))?;
    Ok(format!("{NAME_PREFIX}{}", id.text()))
}

async fn disk_directory(env: &Env, name: &str) -> Result<Handle, String> {
    let root = env.files.root().await.map_err(|error| error.to_string())?;
    let disks = env.files.child(root, ROOT).await.map_err(|error| error.to_string())?;
    env.files.child(disks, &format!("{name}-{VERSION}")).await.map_err(|error| error.to_string())
}

async fn names(env: &Env, name: &str) -> Result<Vec<String>, String> {
    let directory = disk_directory(env, name).await?;
    let mut listed = env.files.list(directory).await.map_err(|error| error.to_string())?;
    listed.sort();
    Ok(listed)
}

async fn contents(env: &Env, name: &str, file: &str) -> Result<Vec<u8>, String> {
    let directory = disk_directory(env, name).await?;
    let handle = env.files.open(directory, file, false).await.map_err(|error| error.to_string())?;
    let length = env.files.length(handle).map_err(|error| error.to_string())?;
    let mut bytes = vec![0; usize::try_from(length).unwrap_or_default()];
    env.files.read(handle, 0, &mut bytes).map_err(|error| error.to_string())?;
    env.files.close(handle).map_err(|error| error.to_string())?;
    Ok(bytes)
}

async fn leftover(env: &Env, name: &str) {
    let Ok(directory) = disk_directory(env, name).await else { return };
    for file in env.files.list(directory).await.unwrap_or_default() {
        let _ = env.files.remove(directory, &file).await;
    }
    let Ok(root) = env.files.root().await else { return };
    if let Ok(disks) = env.files.child(root, ROOT).await {
        let _ = env.files.remove(disks, &format!("{name}-{VERSION}")).await;
    }
}

async fn scenario<F, T>(body: impl FnOnce(String) -> F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    let name = unique()?;
    let result = body(name.clone()).await;
    let platform = Rc::new(BrowserPlatform::default());
    platform.attach_own(OWN_MEMORY);
    leftover(&Env::new(&platform, executor()), &name).await;
    result
}

fn dedicated() -> Run {
    Box::pin(async {
        let platform = BrowserPlatform::default();
        ensure_eq(&platform.support(), &Support::Available, "where the OPFS disks can run")
    })
}

fn persists() -> Run {
    Box::pin(scenario(|name| async move {
        let first = opened(&name, FOUR_MIB).await?;
        let written = pattern(7);
        first.write(5 * BLOCK_BYTES, &written).await?;
        first.flush().await?;
        let created = first.logs().iter().any(|line| line.contains("created from the template (2 blocks)"));
        first.disk.close();
        let second = opened(&name, FOUR_MIB).await?;
        ensure(created, || format!("the first open did not say it made the disk: {:?}", first.logs()))?;
        let again: Vec<String> =
            second.logs().into_iter().filter(|line| line.contains("user disk")).collect();
        ensure_eq(&again, &Vec::<String>::new(), "what the second open said")?;
        ensure_eq(&second.read(5 * BLOCK_BYTES, BLOCK).await?, &written, "the block the first disk wrote")?;
        let kept = second.read(2 * BLOCK_BYTES, TEMPLATE_PEEK).await?;
        ensure_eq(&kept, &vec![SECOND_FILL; TEMPLATE_PEEK], "the template block")?;
        ensure_eq(&second.disk.facts().flags, &(FLAG_FLUSH | FLAG_DISCARD | FLAG_WRITE_ZEROES), "the flags")?;
        let files = names(&second.env, &name).await?;
        second.disk.close();
        ensure_eq(&files, &vec!["e0".to_owned(), "meta".to_owned()], "the files of the disk")
    }))
}

fn layout() -> Run {
    Box::pin(scenario(|name| async move {
        let disk = opened(&name, THIRTY_TWO_MIB).await?;
        let far = EXTENT + 3 * BLOCK_BYTES;
        let written = pattern(3);
        disk.write(far, &written).await?;
        disk.flush().await?;
        disk.disk.close();
        let meta = contents(&disk.env, &name, "meta").await?;
        let second = contents(&disk.env, &name, "e1").await?;
        let files = names(&disk.env, &name).await?;
        ensure_eq(&meta[..MAGIC.len()].to_vec(), &MAGIC.to_vec(), "the magic of the header")?;
        ensure_eq(
            &files,
            &vec!["e0".to_owned(), "e1".to_owned(), "meta".to_owned()],
            "the files of the disk",
        )?;
        let at = 3 * BLOCK;
        ensure_eq(&second[at..at + BLOCK].to_vec(), &written, "the block in its extent")?;
        ensure_eq(&second.len(), &(3 * BLOCK + BLOCK), "the length of the second extent")
    }))
}

fn grows() -> Run {
    Box::pin(scenario(|name| async move {
        let first = opened(&name, FOUR_MIB).await?;
        let written = pattern(11);
        first.write(3 * BLOCK_BYTES, &written).await?;
        first.flush().await?;
        first.disk.close();
        let second = opened(&name, EIGHT_MIB).await?;
        ensure_eq(&second.disk.facts().size, &EIGHT_MIB, "the size of the grown disk")?;
        let said = second
            .logs()
            .iter()
            .any(|line| line.contains("the size was increased from") && line.contains("GiB"));
        ensure(said, || format!("the open did not say it grew: {:?}", second.logs()))?;
        ensure_eq(&second.read(3 * BLOCK_BYTES, BLOCK).await?, &written, "the block after the growth")?;
        second.disk.close();
        Ok(())
    }))
}

fn busy() -> Run {
    Box::pin(scenario(|name| async move {
        let first = opened(&name, FOUR_MIB).await?;
        let started = abi::monotonic();
        let second = opened(&name, FOUR_MIB).await?;
        let waited = abi::monotonic() - started;
        ensure(waited >= BUSY_WAIT_MS, || format!("waited {waited} ms"))?;
        let notice = second.logs().into_iter().find(|line| line.contains("in use")).unwrap_or_default();
        ensure(notice.contains("is in use (open in another tab or worker)"), || format!("{notice:?}"))?;
        first.write(0, &pattern(1)).await?;
        ensure(matches!(second.disk, Disk::Memory(_)), || "the second disk is not a memory disk".to_owned())?;
        first.disk.close();
        Ok(())
    }))
}

fn discards() -> Run {
    Box::pin(scenario(|name| async move {
        let disk = opened(&name, THIRTY_TWO_MIB).await?;
        let written = vec![THIRD_FILL; 2 * BLOCK];
        disk.write(EXTENT, &written).await?;
        disk.flush().await?;
        let before = names(&disk.env, &name).await?;
        disk.opfs()?.write_zeroes(EXTENT, EXTENT).await.map_err(|error| error.to_string())?;
        let after = names(&disk.env, &name).await?;
        let inside = 2 * EXTENT + ZEROED_SECTORS_IN * SECTOR;
        disk.opfs()?.write_zeroes(inside, SECTOR).await.map_err(|error| error.to_string())?;
        let zeroed = disk.read(EXTENT, BLOCK).await?;
        disk.disk.close();
        let listed = |files: &[&str]| files.iter().map(|file| (*file).to_owned()).collect::<Vec<String>>();
        ensure_eq(&before, &listed(&["e0", "e1", "meta"]), "the files before the discard")?;
        ensure_eq(&after, &listed(&["e0", "meta"]), "the files after the discard")?;
        ensure(zeroed.iter().all(|byte| *byte == 0), || "the discarded extent still holds bytes".to_owned())
    }))
}

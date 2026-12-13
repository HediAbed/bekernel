use std::rc::Rc;

use host_browser::{Handle, abi, on, request};
use host_core::{
    BootSpec, BootStage, DiskSpec, KernelSource, Progress, both, cpu_count, expected_length,
    parse_layer_manifest, socket_url,
};

use crate::config::{
    DATA_DISK_BYTES, DATA_DISK_NAME, DATA_DISK_VERSION, KERNEL_PATH, LAYER_MANIFEST_FILE, LAYERS_LOCATION,
    MEMORY_FALLBACK_MIB, MEMORY_MIB, WISP_ROUTE,
};
use crate::console::ring_memory;
use crate::page::Page;
use crate::session::{BootFailure, Hooks, Session};

const NO_JSPI: &str = "The browser does not support JSPI (WebAssembly.Suspending and WebAssembly.promising)";
const NO_SHARED_MEMORY: &str = "The page cannot share memory with the kernel worker";
const NO_PROGRESS_TAG: u32 = 0;
const HTTP_OK_FROM: u32 = 200;
const HTTP_OK_BELOW: u32 = 300;
const DECODED_LENGTH_HEADER: &str = "x-decoded-length";
const ENCODING_HEADER: &str = "content-encoding";
const LENGTH_HEADER: &str = "content-length";
const DIRECTORY_SUFFIX: &str = "/";
const READ_FAILED: u32 = 0;

fn failure(stage: BootStage, message: impl Into<String>) -> BootFailure {
    BootFailure { stage, message: message.into() }
}

fn error_message(error: Handle) -> String {
    let message = abi::error_message_of(error);
    abi::release(error);
    message
}

fn download_failure(url: &str, error: Handle) -> BootFailure {
    failure(BootStage::Boot, format!("The download of {url} failed: {}", error_message(error)))
}

fn wisp_url() -> String {
    socket_url(&abi::resolve_url(WISP_ROUTE, &abi::location()))
}

struct Response {
    handle: Handle,
    url: String,
}

async fn get(url: &str) -> Result<(Handle, u32), Handle> {
    let (tag, reply) = request(|event| {
        let status = if event.failed { 0 } else { abi::response_status(event.value()) };
        (event.failed, event.keep(), status)
    });
    abi::start_get(url, tag);
    let (failed, handle, status) = reply.await;
    if failed { Err(handle) } else { Ok((handle, status)) }
}

async fn fetch_ok(url: &str) -> Result<Response, BootFailure> {
    let (handle, status) = get(url).await.map_err(|error| {
        failure(BootStage::Download, format!("The download of {url} failed: {}", error_message(error)))
    })?;
    if !(HTTP_OK_FROM..HTTP_OK_BELOW).contains(&status) {
        let text = format!("The download of {url} failed: HTTP {status} {}", abi::status_text_of(handle));
        abi::release(handle);
        return Err(failure(BootStage::Download, text.trim().to_owned()));
    }
    let reported = abi::url_of(handle);
    Ok(Response { handle, url: if reported.is_empty() { url.to_owned() } else { reported } })
}

fn expected_response_length(response: Handle) -> u64 {
    let header = |name: &str| abi::header_of(response, name);
    expected_length(
        header(DECODED_LENGTH_HEADER).as_deref(),
        header(ENCODING_HEADER).as_deref(),
        header(LENGTH_HEADER).as_deref(),
    )
}

fn download_reporter(session: &Rc<Session>, total: u64) -> u32 {
    let weak = Rc::downgrade(session);
    on(move |event| {
        if let Some(session) = weak.upgrade() {
            session.report(&Progress::Download { loaded: u64::from(event.extra), total, done: false });
        }
    })
}

async fn collect(session: &Rc<Session>, response: &Response) -> Result<Handle, BootFailure> {
    let total = expected_response_length(response.handle);
    session.report(&Progress::Download { loaded: 0, total, done: false });
    let (tag, body) = request(|event| (event.failed, event.keep(), u64::from(event.extra)));
    abi::start_collect(response.handle, tag, download_reporter(session, total));
    let (failed, handle, loaded) = body.await;
    abi::release(response.handle);
    if failed {
        let message = error_message(handle);
        return Err(failure(
            BootStage::Download,
            format!("The download of {} failed: {message}", response.url),
        ));
    }
    session.report(&Progress::Download { loaded, total, done: true });
    Ok(handle)
}

async fn compile_stream(session: &Rc<Session>, response: &Response) -> Result<Handle, BootFailure> {
    let total = expected_response_length(response.handle);
    session.report(&Progress::Download { loaded: 0, total, done: false });
    let (tag, compiled) = request(|event| (event.failed, event.keep(), event.extra));
    abi::start_compile_stream(response.handle, tag, download_reporter(session, total));
    let (failed, handle, stage) = compiled.await;
    abi::release(response.handle);
    if !failed {
        session.report(&Progress::Download { loaded: total, total, done: true });
        return Ok(handle);
    }
    let message = error_message(handle);
    if stage == READ_FAILED {
        return Err(failure(
            BootStage::Download,
            format!("The download of {} failed: {message}", response.url),
        ));
    }
    Err(failure(BootStage::Compile, format!("The kernel could not be compiled: {message}")))
}

async fn download_kernel(session: &Rc<Session>, smp: bool) -> Result<KernelSource, BootFailure> {
    let url = abi::resolve_url(KERNEL_PATH, &abi::location());
    let response = fetch_ok(&url).await?;
    if smp {
        collect(session, &response).await.map(KernelSource::Bytes)
    } else {
        compile_stream(session, &response).await.map(KernelSource::Module)
    }
}

async fn layer_specs() -> Result<Vec<DiskSpec>, BootFailure> {
    let location = if LAYERS_LOCATION.ends_with(DIRECTORY_SUFFIX) {
        LAYERS_LOCATION.to_owned()
    } else {
        format!("{LAYERS_LOCATION}{DIRECTORY_SUFFIX}")
    };
    let directory = abi::resolve_url(&location, &abi::location());
    let manifest_url = abi::resolve_url(LAYER_MANIFEST_FILE, &directory);
    let (handle, status) =
        get(&manifest_url).await.map_err(|error| download_failure(&manifest_url, error))?;
    if !(HTTP_OK_FROM..HTTP_OK_BELOW).contains(&status) {
        abi::release(handle);
        return Err(failure(
            BootStage::Download,
            format!("The download of {manifest_url} failed: HTTP {status}"),
        ));
    }
    let (tag, text) = request(|event| (event.failed, event.keep(), event.extra));
    abi::start_collect(handle, tag, NO_PROGRESS_TAG);
    let (failed, buffer, length) = text.await;
    abi::release(handle);
    if failed {
        return Err(download_failure(&manifest_url, buffer));
    }
    let bytes = crate::platform::platform().read_bytes(buffer, 0, length as usize);
    abi::release(buffer);
    let entries = parse_layer_manifest(&String::from_utf8_lossy(&bytes))
        .map_err(|error| failure(BootStage::Boot, error.to_string()))?;
    Ok(entries
        .into_iter()
        .map(|entry| DiskSpec::Http { url: abi::resolve_url(&entry.file, &directory), size: entry.size })
        .collect())
}

pub async fn create(page: &Rc<Page>, hooks: Hooks) -> Result<Rc<Session>, BootFailure> {
    if !abi::has_jspi() {
        return Err(failure(BootStage::Support, NO_JSPI));
    }
    if !abi::can_share_memory() {
        return Err(failure(BootStage::Support, NO_SHARED_MEMORY));
    }
    let cpus = cpu_count(abi::cores());
    let console = if cpus > 1 {
        Some(ring_memory().map_err(|error| failure(BootStage::Boot, error_message(error)))?)
    } else {
        None
    };
    let display = page.screen_size();
    let session = Session::open(hooks, console).map_err(|message| failure(BootStage::Boot, message))?;
    *page.session.borrow_mut() = Some(Rc::clone(&session));
    session.report(&Progress::Compile);
    let started = abi::monotonic();
    let (kernel, layers) = both(download_kernel(&session, cpus > 1), layer_specs()).await;
    let (kernel, layers) = match (kernel, layers) {
        (Ok(kernel), Ok(layers)) => (kernel, layers),
        (Err(failed), _) | (_, Err(failed)) => {
            session.abandon(failed.message.clone());
            return Err(failed);
        }
    };
    session.report(&Progress::Compiled { ms: abi::monotonic() - started });
    session.post_boot(BootSpec {
        kernel,
        layers,
        disks: vec![DiskSpec::Data {
            name: DATA_DISK_NAME.to_owned(),
            version: DATA_DISK_VERSION.to_owned(),
            size: DATA_DISK_BYTES,
        }],
        net_servers: Some(vec![wisp_url()]),
        memory_mib: MEMORY_MIB,
        fallback_mib: MEMORY_FALLBACK_MIB.to_vec(),
        cpus,
        display: Some(display),
        shared: session.control_buffer(),
        console: session.console_ring(),
        sound: Some(page.audio.borrow().ring),
    });
    session.started().wait().await.map(|()| session)
}

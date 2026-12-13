use host_browser::js::{self, Arg, Js, UNDEFINED};
use host_browser::{Handle, abi, request};
use host_core::{BootStage, DiskSpec};

use crate::boot::{Boot, Machine};
use crate::harness::{Case, Run, asynchronous, ensure, ensure_eq};
use crate::kernel::Kernel;

const LAYERS_URL: &str = "/image/";
const MANIFEST: &str = "/image/layers.json";
const SCRIPT: &str = "/harness/rust.js";
const MISSING: &str = "/image/missing.erofs";
const DATADISK_SECTION: &str = "bekernel.datadisk";
const NOT_SPARSE_BYTES: usize = 64;
const DATA_DISK_BYTES: u64 = 8 * 1_048_576;
const DATA_VERSION: &str = "v1";
const FETCH: &str = "fetch";
const TEXT: &str = "text";
const ARRAY_BUFFER: &str = "arrayBuffer";
const MISSING_SIZE: u64 = 1;

pub fn cases() -> Vec<Case> {
    vec![
        asynchronous("a template that is not a sparse image stops the boot with the reason", not_sparse),
        asynchronous("a kernel without a data disk template stops the boot", no_template),
        asynchronous("a layer whose size differs from the manifest is refused with both sizes", wrong_size),
        asynchronous(
            "a file that is not an erofs image and a file that does not exist are refused by name",
            not_erofs_and_missing,
        ),
    ]
}

fn data_disk(name: &str) -> DiskSpec {
    DiskSpec::Data { name: name.to_owned(), version: DATA_VERSION.to_owned(), size: DATA_DISK_BYTES }
}

fn kernel_with(template: Option<Vec<u8>>) -> Kernel {
    let mut kernel = Kernel::halting(0);
    if let Some(bytes) = template {
        kernel.sections.push((DATADISK_SECTION.to_owned(), bytes));
    }
    kernel
}

async fn refusal(boot: Boot, kernel: Kernel) -> Result<String, String> {
    let outcome = Machine::run(&boot, &kernel).await?;
    let (stage, message) = outcome.boot_error().ok_or("the boot did not fail")?;
    ensure_eq(&stage, &BootStage::Boot, "the failing stage")?;
    Ok(message)
}

fn not_sparse() -> Run {
    Box::pin(async {
        let boot = Boot { disks: vec![data_disk("broken")], ..Boot::default() };
        let message = refusal(boot, kernel_with(Some(vec![0; NOT_SPARSE_BYTES]))).await?;
        ensure(message.contains("not a kwsparse image"), || format!("{message:?}"))
    })
}

fn no_template() -> Run {
    Box::pin(async {
        let boot = Boot { disks: vec![data_disk("none")], ..Boot::default() };
        let message = refusal(boot, kernel_with(None)).await?;
        ensure(message.contains("no template"), || format!("{message:?}"))
    })
}

async fn resolved(promise: js::Value) -> Result<Handle, String> {
    let (tag, outcome) =
        request(|event| if event.failed { Err(event.value().text()) } else { Ok(event.keep()) });
    js::then(promise.handle(), tag).map_err(|error| error.text())?;
    outcome.await
}

async fn response_of(url: &str) -> Result<Handle, String> {
    let fetch = js::global(FETCH);
    let promise = js::apply(fetch, UNDEFINED, &[Arg::from(url)]).map_err(|error| error.text())?;
    resolved(promise).await
}

async fn text_of(url: &str) -> Result<String, String> {
    let response = response_of(url).await?;
    let promise = response.call(TEXT, &[]).map_err(|error| error.text())?;
    Ok(resolved(promise).await?.text())
}

async fn length_of(url: &str) -> Result<u64, String> {
    let response = response_of(url).await?;
    let promise = response.call(ARRAY_BUFFER, &[]).map_err(|error| error.text())?;
    Ok(abi::length_of(resolved(promise).await?))
}

async fn first_layer() -> Result<(String, u64), String> {
    let manifest: serde_json::Value =
        serde_json::from_str(&text_of(MANIFEST).await?).map_err(|error| error.to_string())?;
    let layer = &manifest["layers"][0];
    let file = layer["file"].as_str().ok_or("the first layer has no file")?;
    let size = layer["size"].as_u64().ok_or("the first layer has no size")?;
    Ok((format!("{LAYERS_URL}{file}"), size))
}

fn wrong_size() -> Run {
    Box::pin(async {
        let (url, size) = first_layer().await?;
        let boot =
            Boot { layers: vec![DiskSpec::Http { url: url.clone(), size: size + 1 }], ..Boot::default() };
        let message = refusal(boot, kernel_with(None)).await?;
        let wanted = format!("{url}: the layer has {size} bytes, the manifest lists {}", size + 1);
        ensure(message.contains(&wanted), || format!("{message:?}"))
    })
}

fn not_erofs_and_missing() -> Run {
    Box::pin(async {
        let size = length_of(SCRIPT).await?;
        let boot = Boot { layers: vec![DiskSpec::Http { url: SCRIPT.to_owned(), size }], ..Boot::default() };
        let message = refusal(boot, kernel_with(None)).await?;
        ensure(message.contains(&format!("{SCRIPT} is not an erofs image")), || format!("{message:?}"))?;
        let boot = Boot {
            layers: vec![DiskSpec::Http { url: MISSING.to_owned(), size: MISSING_SIZE }],
            ..Boot::default()
        };
        let message = refusal(boot, kernel_with(None)).await?;
        ensure(message.contains(&format!("{MISSING}: HTTP 404")), || format!("{message:?}"))
    })
}

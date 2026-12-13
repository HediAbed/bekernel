use host_browser::{Handle, abi, request};
use kernel_abi::{CMDLINE_SECTION, INITRD_SECTION};
use kernel_image::smp_kernel_from_bundle;

use crate::shared::platform;

pub fn has_boot_sections(module: Handle) -> bool {
    [INITRD_SECTION, CMDLINE_SECTION].into_iter().all(|name| match abi::custom_section_of(module, name) {
        Some(section) => {
            abi::release(section);
            true
        }
        None => false,
    })
}

fn derived(bundle: Vec<u8>, smp: bool) -> Result<Vec<u8>, String> {
    if !smp {
        return Ok(bundle);
    }
    match smp_kernel_from_bundle(&bundle) {
        Ok(Some(derived)) => Ok(derived),
        Ok(None) => Ok(bundle),
        Err(error) => Err(format!("The SMP kernel could not be created from the kernel file: {error}")),
    }
}

async fn compile(image: &[u8]) -> Result<Handle, String> {
    let (tag, compiled) = request(|event| {
        let handle = event.keep();
        if event.failed { Err(handle) } else { Ok(handle) }
    });
    abi::start_compile(image, tag);
    compiled.await.map_err(|error| {
        let message = abi::error_message_of(error);
        abi::release(error);
        format!("The kernel could not be compiled: {message}")
    })
}

pub async fn load_module(bytes: Handle, length: usize, smp: bool) -> Result<Handle, String> {
    let bundle = platform().read_bytes(bytes, 0, length);
    compile(&derived(bundle, smp)?).await
}

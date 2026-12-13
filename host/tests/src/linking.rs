use host_browser::abi;
use host_browser::js::{self, Arg, Js, Value};
use host_browser::request;

use crate::harness::{Case, Run, Verdict, asynchronous, ensure, ensure_eq};

const WASM_HEADER: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
const TYPE_SECTION: u8 = 1;
const IMPORT_SECTION: u8 = 2;
const FUNCTION_TYPE: u8 = 0x60;
const FUNCTION_KIND: u8 = 0;
const FIRST_TYPE: u8 = 0;
const TYPE_SECTION_BODY: [u8; 4] = [1, FUNCTION_TYPE, 0, 0];
const KERNEL_MODULE: &str = "bekernel";
const PAGES: u32 = 1;
const UNPROVIDED: [&str; 2] = ["nowhere_one", "nowhere_two"];
const PROVIDED: [&str; 1] = ["host_attach"];

pub fn cases() -> Vec<Case> {
    vec![
        asynchronous(
            "refuses a kernel that imports functions nobody provides, naming every one of them",
            refuses_missing_imports,
        ),
        asynchronous("starts a kernel whose imports are exports of the host", starts_with_host_exports),
    ]
}

fn message(error: &Value) -> String {
    abi::error_message_of(error.handle())
}

fn named(text: &str) -> Vec<u8> {
    let length = u8::try_from(text.len()).unwrap_or_default();
    let mut bytes = vec![length];
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

fn module_importing(names: &[&str]) -> Vec<u8> {
    let mut body = vec![u8::try_from(names.len()).unwrap_or_default()];
    for name in names {
        body.extend(named(KERNEL_MODULE));
        body.extend(named(name));
        body.extend([FUNCTION_KIND, FIRST_TYPE]);
    }
    let mut bytes = WASM_HEADER.to_vec();
    bytes.push(TYPE_SECTION);
    bytes.push(u8::try_from(TYPE_SECTION_BODY.len()).unwrap_or_default());
    bytes.extend(TYPE_SECTION_BODY);
    bytes.push(IMPORT_SECTION);
    bytes.push(u8::try_from(body.len()).unwrap_or_default());
    bytes.extend(body);
    bytes
}

fn instantiate(names: &'static [&'static str]) -> Run {
    Box::pin(async move {
        let bytes = module_importing(names);
        let view = js::own_view(bytes.as_ptr().addr(), bytes.len()).map_err(|error| message(&error))?;
        let module = js::construct_in("WebAssembly", "Module", &[Arg::from(&view)])
            .map_err(|error| message(&error))?;
        let memory = abi::new_memory(PAGES, false).map_err(abi::error_message_of)?;
        let (tag, settled) = request(|event| (event.failed, abi::error_message_of(event.value())));
        abi::start_instantiate(module.handle(), memory, tag);
        let (failed, reason) = settled.await;
        abi::release(memory);
        check(names, failed, &reason)
    })
}

fn check(names: &[&str], failed: bool, reason: &str) -> Verdict {
    if names == PROVIDED {
        return ensure_eq(&failed, &false, "the kernel failed to start");
    }
    ensure(failed, || "a kernel with missing imports started".to_owned())?;
    let wanted = format!(
        "the host does not provide the kernel imports {KERNEL_MODULE}.{}, {KERNEL_MODULE}.{}",
        names[0], names[1]
    );
    ensure(reason.contains(&wanted), || format!("the refusal was {reason:?}, wanted {wanted:?}"))
}

fn refuses_missing_imports() -> Run {
    instantiate(&UNPROVIDED)
}

fn starts_with_host_exports() -> Run {
    instantiate(&PROVIDED)
}

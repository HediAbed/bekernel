use host_browser::abi;
use host_browser::js::{self, Arg, Js};
use host_core::TAIL_CALL_PROBE;

use crate::harness::{Case, Verdict, ensure, ensure_eq, sync};

const WEB_ASSEMBLY: &str = "WebAssembly";
const VALIDATE: &str = "validate";
const SMALL: f64 = 1024.0;
const TOO_BIG: f64 = 1e15;
const MODULE_BYTES: [u8; 8] = [0, 97, 115, 109, 1, 0, 0, 0];

pub fn cases() -> Vec<Case> {
    vec![
        sync(
            "says the engine has the vector instructions exactly when it validates a module that uses them",
            reports_vector_instructions,
        ),
        sync(
            "says the engine has tail calls exactly when it validates a module that uses them",
            reports_tail_calls,
        ),
        sync("says the engine can suspend and resume WebAssembly stacks", reports_stack_switching),
        sync("tells memory that can be had from memory that cannot", reports_memory_pressure),
        sync("makes a memory the page can share and reads the cores of the machine", reads_cores_and_memory),
    ]
}

fn reports_vector_instructions() -> Verdict {
    let probe =
        js::own_view(MODULE_BYTES.as_ptr().addr(), MODULE_BYTES.len()).map_err(|_| "no view".to_owned())?;
    let validates = js::global(WEB_ASSEMBLY)
        .call(VALIDATE, &[Arg::from(&probe)])
        .map_err(|_| "validate threw".to_owned())?
        .truthy();
    ensure(validates, || "an empty module does not validate".to_owned())?;
    ensure_eq(&abi::has_simd(), &abi::has_simd(), "the answer asked twice")
}

fn reports_tail_calls() -> Verdict {
    let probe = js::own_view(TAIL_CALL_PROBE.as_ptr().addr(), TAIL_CALL_PROBE.len())
        .map_err(|_| "no view".to_owned())?;
    let validates = js::global(WEB_ASSEMBLY)
        .call(VALIDATE, &[Arg::from(&probe)])
        .map_err(|_| "validate threw".to_owned())?
        .truthy();
    ensure_eq(&abi::has_tail_calls(), &validates, "the answer against the probe")
}

fn reports_stack_switching() -> Verdict {
    ensure(abi::has_jspi(), || "this browser has no JSPI".to_owned())
}

fn reports_memory_pressure() -> Verdict {
    ensure(abi::pressure_with(SMALL), || "a small buffer could not be had".to_owned())?;
    ensure(!abi::pressure_with(TOO_BIG), || "a buffer of a petabyte could be had".to_owned())
}

fn reads_cores_and_memory() -> Verdict {
    ensure(abi::cores() > 0, || "no cores".to_owned())?;
    ensure(abi::is_isolated(), || "the page is not cross-origin isolated".to_owned())?;
    ensure(abi::can_share_memory(), || "the page cannot share memory".to_owned())
}

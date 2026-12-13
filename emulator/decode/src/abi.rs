#![allow(unsafe_code)]

#[cfg(all(feature = "panic-trap", panic = "abort"))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    trap()
}

#[cfg(all(panic = "abort", target_arch = "wasm64"))]
fn trap() -> ! {
    core::arch::wasm64::unreachable()
}

#[cfg(all(panic = "abort", not(target_arch = "wasm64")))]
fn trap() -> ! {
    loop {}
}

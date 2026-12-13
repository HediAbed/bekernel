use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::thread;

use vm_host::{
    DiskSpec, DisplaySize, ExecOptions, Guest, GuestDisplay, GuestOptions, Logger, SoundWriter, bundled_boot,
    create_image,
};

use super::environment::Environment;
use super::failure::{Outcome, ensure};
use super::session::SUCCESS;
use super::suite::Stops;

const WASM32_MAX_MEMORY_MIB: u32 = 4096;
const TEST_MACHINE_MAX_CPUS: usize = 4;
const TEXT_MACHINE_MEMORY_MIB: u32 = 2048;
const DATA_DISK_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const STANDARD_DPI: f64 = 96.0;
pub const ROOT_USER: &str = "root";
pub const DESKTOP_DISPLAY: DisplaySize = DisplaySize { width: 1280, height: 800 };

#[derive(Debug, Clone, Copy, Default)]
pub struct DesktopOptions {
    pub memory_mib: Option<u32>,
}

pub fn guest_logger() -> Logger {
    Logger::new(|line| {
        let _ = writeln!(io::stderr(), "{}", vm_host::printable_text(line));
    })
}

pub fn test_cpus() -> u32 {
    let available = thread::available_parallelism().map_or(1, usize::from);
    u32::try_from(available.min(TEST_MACHINE_MAX_CPUS)).unwrap_or(1)
}

pub fn create_data_disk(path: &Path) -> Outcome {
    let environment = Environment::read()?;
    let template = bundled_boot(&fs::read(&environment.kernel)?)?.data_disk_template()?;
    create_image(path, template, DATA_DISK_BYTES)?;
    Ok(())
}
pub fn boot_without_display(stops: &Stops, layers: &Path, disk: Option<&Path>, cpus: u32) -> Outcome<Guest> {
    let environment = Environment::read()?;
    let disks =
        disk.map(|path| DiskSpec { path: path.to_path_buf(), read_only: false }).into_iter().collect();
    let guest = Guest::boot(GuestOptions {
        kernel: environment.kernel,
        smp_kernel: environment.smp_kernel,
        layers: layers.to_path_buf(),
        disks,
        cpus,
        memory_mib: TEXT_MACHINE_MEMORY_MIB,
        display: None,
        sound: None,
        network: false,
        log: Logger::new(|_| {}),
    })?;
    stops.watch(&guest);
    Ok(guest)
}

pub fn shell(guest: &Guest, script: &str) -> Outcome<String> {
    let result = guest.exec("/bin/sh", &["-c", script], &ExecOptions::as_user(ROOT_USER))?;
    ensure(result.exit_code == Some(SUCCESS), || format!("{script}: {}", result.stderr))?;
    Ok(result.stdout.trim().to_owned())
}

pub fn boot_desktop(
    stops: &Stops,
    size: DisplaySize,
    options: DesktopOptions,
    sound: Option<SoundWriter>,
) -> Outcome<Guest> {
    let environment = Environment::read()?;
    let guest = Guest::boot(GuestOptions {
        kernel: environment.kernel,
        smp_kernel: environment.smp_kernel,
        layers: environment.layers,
        disks: Vec::new(),
        cpus: test_cpus(),
        memory_mib: options.memory_mib.unwrap_or(WASM32_MAX_MEMORY_MIB),
        display: Some(GuestDisplay { size, dpi: Some(STANDARD_DPI) }),
        sound,
        network: true,
        log: guest_logger(),
    })?;
    stops.watch(&guest);
    Ok(guest)
}

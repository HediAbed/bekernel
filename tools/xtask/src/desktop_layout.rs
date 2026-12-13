use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Display {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildMachine {
    #[serde(rename = "memoryMiB")]
    pub memory_mib: u32,
    pub max_cpus: u32,
    pub display: Display,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuestMounts {
    pub source: String,
    pub downloads: String,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuestCommands {
    pub install_desktop_packages: String,
    pub install_chromium: String,
    pub install_vscodium: String,
    pub install_desktop: String,
    pub run_warm_up: String,
    pub export: String,
    pub sync: String,
    pub power_off: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopLayout {
    pub distro_name: String,
    pub layer_id_hash_length: usize,
    pub layer_file_suffix: String,
    pub uuid_group_lengths: Vec<usize>,
    pub build_data_disk_bytes: u64,
    pub machine: BuildMachine,
    pub mounts: GuestMounts,
    pub commands: GuestCommands,
}

const BYTES_PER_GIB: u64 = 1024 * 1024 * 1024;
const GUEST_MOUNT_ROOT: &str = "/mnt/desktop-build";
const BUILD_DATA_DISK_GIB: u64 = 32;
const WASM32_MAX_MEMORY_MIB: u32 = 4096;
const BUILD_MACHINE_MAX_CPUS: u32 = 8;
const BUILD_DISPLAY_WIDTH: u32 = 1280;
const BUILD_DISPLAY_HEIGHT: u32 = 800;
const DISTRO_NAME: &str = "xfce";
const LAYER_ID_HASH_LENGTH: usize = 16;
const LAYER_FILE_SUFFIX: &str = "erofs";
const UUID_GROUP_LENGTHS: [usize; 5] = [8, 4, 4, 4, 12];
const SYNC_COMMAND: &str = "/bin/sync";
const POWER_OFF_COMMAND: &str = "/usr/local/sbin/poweroff";

fn guest_mounts() -> GuestMounts {
    GuestMounts {
        source: format!("{GUEST_MOUNT_ROOT}/guest"),
        downloads: format!("{GUEST_MOUNT_ROOT}/downloads"),
        output: format!("{GUEST_MOUNT_ROOT}/output"),
    }
}

fn guest_commands(source: &str) -> GuestCommands {
    let provision = |script: &str| format!("{source}/provision/{script}");
    GuestCommands {
        install_desktop_packages: provision("install-desktop-packages.sh"),
        install_chromium: provision("install-chromium.sh"),
        install_vscodium: provision("install-vscodium.sh"),
        install_desktop: provision("install-desktop.sh"),
        run_warm_up: provision("run-warm-up.sh"),
        export: provision("export.sh"),
        sync: SYNC_COMMAND.to_owned(),
        power_off: POWER_OFF_COMMAND.to_owned(),
    }
}

pub fn desktop_layout() -> DesktopLayout {
    let mounts = guest_mounts();
    DesktopLayout {
        distro_name: DISTRO_NAME.to_owned(),
        layer_id_hash_length: LAYER_ID_HASH_LENGTH,
        layer_file_suffix: LAYER_FILE_SUFFIX.to_owned(),
        uuid_group_lengths: UUID_GROUP_LENGTHS.to_vec(),
        build_data_disk_bytes: BUILD_DATA_DISK_GIB * BYTES_PER_GIB,
        machine: BuildMachine {
            memory_mib: WASM32_MAX_MEMORY_MIB,
            max_cpus: BUILD_MACHINE_MAX_CPUS,
            display: Display { width: BUILD_DISPLAY_WIDTH, height: BUILD_DISPLAY_HEIGHT },
        },
        commands: guest_commands(&mounts.source),
        mounts,
    }
}
#[cfg(test)]
mod tests {
    use build_record::sha256_hex;

    use super::*;

    const KEYED_DESCRIPTION_SHA256: &str = "106e6730f1c21f26850672fb0336f3cec34d976fed88a2e5cab22529422aeb50";

    #[test]
    fn the_machine_description_the_warm_up_key_hashes_is_unchanged() {
        let description = serde_json::to_string(&desktop_layout()).unwrap();
        assert_eq!(sha256_hex(description.as_bytes()), KEYED_DESCRIPTION_SHA256);
    }
}

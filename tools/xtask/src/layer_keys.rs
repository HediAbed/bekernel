use std::fs;
use std::path::{Path, PathBuf};

use build_record::{AptSnapshot, sha256_hex};

use crate::desktop_pins::DesktopPins;
use crate::{XtaskError, files};

const PROVISION: &str = "provision";
const PACKAGES_FILE: &str = "packages";
const SYSTEM_ROOT: &str = "system/";
const HOME_ROOT: &str = "home/";
const SESSION_HOME: &str = "/home/user/";
const ARCHIVE_ROOT: &str = "./";
const PART_END: &[u8] = b"\0";
const DESKTOP_SCRIPTS: [&str; 2] = ["install-desktop-packages.sh", "layer-common.sh"];
const CHROMIUM_SCRIPTS: [&str; 2] = ["install-chromium.sh", "layer-common.sh"];
const VSCODIUM_SCRIPTS: [&str; 2] = ["install-vscodium.sh", "layer-common.sh"];
const OURS_SCRIPTS: [&str; 3] = ["install-desktop.sh", "common.sh", "layer-common.sh"];
const GUEST_FILES_THE_WARM_UP_DOES_NOT_READ: [&str; 14] = [
    "packages",
    "provision/install-desktop-packages.sh",
    "provision/install-chromium.sh",
    "provision/install-vscodium.sh",
    "provision/export.sh",
    "system/usr/sbin/shutdown",
    "system/etc/profile.d/apt-sudo.sh",
    "system/etc/polkit-1/rules.d/50-desktop.rules",
    "system/etc/pulse/daemon.conf.d/sample-rate.conf",
    "home/Welcome.txt",
    "home/.config/mimeapps.list",
    "home/.config/xfce4/helpers.rc",
    "home/.config/xfce4/labwc/rc.xml",
    "system/usr/share/glib-2.0/schemas/90_desktop.gschema.override",
];

const JOB_RUNNER_DIRECTORIES: [&str; 11] = [
    "tools/vm-host",
    "tools/egress-policy",
    "host/core",
    "devices/kit",
    "devices/block",
    "devices/input",
    "devices/net-stack",
    "devices/virtio",
    "devices/virtio-gpu",
    "devices/vsock",
    "devices/wasi",
];

pub struct KeyInputs<'a> {
    pub root: &'a Path,
    pub guest: &'a Path,
    pub pins: &'a DesktopPins,
    pub snapshot: &'a AptSnapshot,
    pub distro_name: &'a str,
    pub machine: &'a str,
}

fn digest_of(parts: &[&[u8]]) -> String {
    let mut bytes = Vec::new();
    for part in parts {
        bytes.extend_from_slice(part);
        bytes.extend_from_slice(PART_END);
    }
    sha256_hex(&bytes)
}

fn json_of(value: &impl serde::Serialize) -> Result<String, XtaskError> {
    serde_json::to_string(value)
        .map_err(|source| XtaskError::JobMessage { job: "layer key".to_owned(), source })
}

fn read(path: &Path) -> Result<Vec<u8>, XtaskError> {
    fs::read(path).map_err(XtaskError::io(path))
}

fn files_below(directory: &Path) -> Result<Vec<PathBuf>, XtaskError> {
    let mut found = files::files_below(directory)?;
    found.sort_by(|left, right| left.as_os_str().cmp(right.as_os_str()));
    Ok(found)
}

fn contents_of(files: &[PathBuf], root: &Path) -> Result<String, XtaskError> {
    let mut parts: Vec<Vec<u8>> = Vec::new();
    for file in files {
        let relative = file.strip_prefix(root).unwrap_or(file);
        parts.push(relative.to_string_lossy().into_owned().into_bytes());
        parts.push(read(file)?);
    }
    let parts: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    Ok(digest_of(&parts))
}

fn provision(guest: &Path, names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(|name| guest.join(PROVISION).join(name)).collect()
}

pub fn base_key(pins: &DesktopPins) -> Result<String, XtaskError> {
    let packing = json_of(&pins.erofs_builder)?;
    Ok(digest_of(&[b"base", pins.base_distro.sha256.as_bytes(), packing.as_bytes()]))
}

pub fn desktop_key(below: &str, inputs: &KeyInputs) -> Result<String, XtaskError> {
    let scripts = contents_of(&provision(inputs.guest, &DESKTOP_SCRIPTS), inputs.guest)?;
    let packages = read(&inputs.guest.join(PACKAGES_FILE))?;
    let snapshot = json_of(inputs.snapshot)?;
    let fixes = json_of(&inputs.pins.windowing_fix_packages)?;
    Ok(digest_of(&[
        b"desktop",
        below.as_bytes(),
        snapshot.as_bytes(),
        fixes.as_bytes(),
        scripts.as_bytes(),
        &packages,
    ]))
}

pub fn chromium_key(below: &str, inputs: &KeyInputs) -> Result<String, XtaskError> {
    let scripts = contents_of(&provision(inputs.guest, &CHROMIUM_SCRIPTS), inputs.guest)?;
    let snapshot = json_of(inputs.snapshot)?;
    Ok(digest_of(&[b"chromium", below.as_bytes(), snapshot.as_bytes(), scripts.as_bytes()]))
}

pub fn vscodium_key(below: &str, inputs: &KeyInputs) -> Result<String, XtaskError> {
    let scripts = contents_of(&provision(inputs.guest, &VSCODIUM_SCRIPTS), inputs.guest)?;
    let snapshot = json_of(inputs.snapshot)?;
    let vscodium = json_of(&inputs.pins.vscodium)?;
    Ok(digest_of(&[
        b"vscodium",
        below.as_bytes(),
        snapshot.as_bytes(),
        vscodium.as_bytes(),
        scripts.as_bytes(),
    ]))
}

pub fn ours_key(below: &str, inputs: &KeyInputs) -> Result<String, XtaskError> {
    let mut files = provision(inputs.guest, &OURS_SCRIPTS);
    files.extend(files_below(&inputs.guest.join("system"))?);
    files.extend(files_below(&inputs.guest.join("home"))?);
    let contents = contents_of(&files, inputs.guest)?;
    Ok(digest_of(&[b"ours", below.as_bytes(), inputs.distro_name.as_bytes(), contents.as_bytes()]))
}

fn read_by_the_warm_up(guest: &Path, file: &Path) -> bool {
    let relative = file.strip_prefix(guest).unwrap_or(file);
    !GUEST_FILES_THE_WARM_UP_DOES_NOT_READ.iter().any(|unread| relative == Path::new(unread))
}

pub fn warm_up_key(below: &str, inputs: &KeyInputs) -> Result<String, XtaskError> {
    let guest_files: Vec<PathBuf> = files_below(inputs.guest)?
        .into_iter()
        .filter(|file| read_by_the_warm_up(inputs.guest, file))
        .collect();
    let guest = contents_of(&guest_files, inputs.guest)?;
    let mut runner_files = Vec::new();
    for directory in JOB_RUNNER_DIRECTORIES {
        runner_files.extend(files_below(&inputs.root.join(directory))?);
    }
    let runner = contents_of(&runner_files, inputs.root)?;
    Ok(digest_of(&[
        b"warm-up",
        below.as_bytes(),
        guest.as_bytes(),
        runner.as_bytes(),
        inputs.machine.as_bytes(),
    ]))
}

fn archive_path_of(relative: &str) -> Option<String> {
    if let Some(below_system) = relative.strip_prefix(SYSTEM_ROOT) {
        return Some(format!("{ARCHIVE_ROOT}{below_system}"));
    }
    relative.strip_prefix(HOME_ROOT).map(|below_home| format!(".{SESSION_HOME}{below_home}"))
}

pub fn warm_up_violations(archive_paths: &[String]) -> Vec<String> {
    let unread: Vec<String> =
        GUEST_FILES_THE_WARM_UP_DOES_NOT_READ.iter().filter_map(|path| archive_path_of(path)).collect();
    archive_paths.iter().filter(|path| unread.contains(path)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_pins::desktop_pins;

    const SCRIPT_NAMES: [&str; 7] = [
        "install-desktop-packages.sh",
        "layer-common.sh",
        "install-chromium.sh",
        "install-vscodium.sh",
        "install-desktop.sh",
        "common.sh",
        "export.sh",
    ];
    const GUEST_FILES: [(&str, &str); 7] = [
        ("packages", "pkg-a pkg-b\n"),
        ("system/etc/a.conf", "cfg\n"),
        ("system/etc/a-b.conf", "b\n"),
        ("system/etc/a/x", "nested\n"),
        ("system/usr/sbin/shutdown", "s\n"),
        ("home/.config/x", "h\n"),
        ("home/Welcome.txt", "w\n"),
    ];
    const MACHINE: &str = "machine-description";
    const EXPECTED_BASE: &str = "9b569f674cd6b4298597d57337dbb6bde03301430f058b0ba68c5b76f977c445";
    const EXPECTED_DESKTOP: &str = "2979ab867e050630dc9b39e56a94092b6e1f2e572a1f1b1b541a91cf33f505a2";
    const EXPECTED_CHROMIUM: &str = "4301e0bb393f29e01b3166c2af78446f10ee0d8a28928fde9a64f38f59629be9";
    const EXPECTED_VSCODIUM: &str = "63e0e8a600174e906bffdf3bc6e7795848e7ca0677cda97821b7d74045c5fb57";
    const EXPECTED_OURS: &str = "957f73b6af03db7dff33eb18c06775378463297a94a293e74eb1769fc56cee3a";
    const EXPECTED_WARM_UP: &str = "6513c36e047341d13454dc92226d1d4837912bd5a0cd5f5399add66a87f2f26f";

    fn write(root: &Path, relative: &str, content: &str) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn snapshot() -> AptSnapshot {
        AptSnapshot { debian: "20261206T204446Z".to_owned(), security: "20261206T145330Z".to_owned() }
    }

    #[test]
    fn keys_the_layers_of_a_fixture_guest_and_the_warm_up_by_the_job_runner_too() {
        let root = tempfile::tempdir().unwrap();
        let guest = root.path().join("guest");
        for directory in JOB_RUNNER_DIRECTORIES {
            write(root.path(), &format!("{directory}/src/lib.rs"), &format!("runner {directory}\n"));
        }
        for name in SCRIPT_NAMES {
            write(&guest, &format!("provision/{name}"), &format!("script {name}\n"));
        }
        for (path, content) in GUEST_FILES {
            write(&guest, path, content);
        }
        let (pins, snapshot) = (desktop_pins(), snapshot());
        let inputs = KeyInputs {
            root: root.path(),
            guest: &guest,
            pins: &pins,
            snapshot: &snapshot,
            distro_name: "xfce",
            machine: MACHINE,
        };
        let base = base_key(&pins).unwrap();
        let desktop = desktop_key(&base, &inputs).unwrap();
        let chromium = chromium_key(&desktop, &inputs).unwrap();
        let vscodium = vscodium_key(&chromium, &inputs).unwrap();
        assert_eq!(
            [
                base,
                desktop,
                chromium,
                vscodium.clone(),
                ours_key(&vscodium, &inputs).unwrap(),
                warm_up_key(&vscodium, &inputs).unwrap(),
            ],
            [
                EXPECTED_BASE,
                EXPECTED_DESKTOP,
                EXPECTED_CHROMIUM,
                EXPECTED_VSCODIUM,
                EXPECTED_OURS,
                EXPECTED_WARM_UP
            ]
        );
        write(root.path(), "tools/vm-host/src/lib.rs", "a changed job runner\n");
        assert_ne!(warm_up_key(&vscodium, &inputs).unwrap(), EXPECTED_WARM_UP);
        assert_eq!(ours_key(&vscodium, &inputs).unwrap(), EXPECTED_OURS);
    }

    #[test]
    fn names_the_archive_paths_the_warm_up_must_not_have_written() {
        let archive: Vec<String> = [
            "./etc/a.conf",
            "./usr/sbin/shutdown",
            "./home/user/Welcome.txt",
            "./home/user/.config/x",
            "./home/user/.config/mimeapps.list",
            "./nothing",
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        assert_eq!(
            warm_up_violations(&archive),
            ["./usr/sbin/shutdown", "./home/user/Welcome.txt", "./home/user/.config/mimeapps.list"]
        );
    }
}

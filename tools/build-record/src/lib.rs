mod hash;
mod layers;
mod pins;
mod settings;
mod values;

use std::fs;
use std::path::{Path, PathBuf};

use serde::de::Error as _;

pub use hash::{hex_encode, sha256_hex, sha256_hex_of_stream};
pub use layers::{LayerEntry, LayerManifest, MANIFEST_FILE};
pub use pins::{ImagePins, KernelPins, LayerPin, Pins};
pub use settings::{
    AptSnapshot, EmulatorSettings, ErofsSettings, ImageCacheSettings, ImageSettings, KernelSettings,
    PinnedDownload, Settings,
};
pub use values::{RelativePath, Sha256Hex, ValueError};

#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path} is not a valid build record: {source}")]
    Parse { path: PathBuf, source: Box<toml::de::Error> },
    #[error("the build record could not be written: {0}")]
    Render(#[from] toml::ser::Error),
}

fn read(path: &Path) -> Result<String, RecordError> {
    fs::read_to_string(path).map_err(|source| RecordError::Io { path: path.to_owned(), source })
}

fn parse_error(path: &Path, source: toml::de::Error) -> RecordError {
    RecordError::Parse { path: path.to_owned(), source: Box::new(source) }
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self, RecordError> {
        Self::parse(&read(path)?).map_err(|source| parse_error(path, source))
    }

    pub fn parse(document: &str) -> Result<Self, toml::de::Error> {
        let settings: Self = toml::from_str(document)?;
        match settings.problem() {
            Some(problem) => Err(toml::de::Error::custom(problem)),
            None => Ok(settings),
        }
    }
}

impl Pins {
    pub fn load(path: &Path) -> Result<Self, RecordError> {
        toml::from_str(&read(path)?).map_err(|source| parse_error(path, source))
    }

    pub fn store(&self, path: &Path) -> Result<(), RecordError> {
        fs::write(path, toml::to_string_pretty(self)?)
            .map_err(|source| RecordError::Io { path: path.to_owned(), source })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str = r#"
        [kernel]
        bundle = "kernel/bekernel.wasm"
        abi = "kernel/abi.json"
        smp_abi = "kernel/abi-smp.json"
        build_script = "kernel/build/build.sh"
        initramfs = "kernel/parts/initramfs.cpio"
        datadisk = "kernel/parts/datadisk.kwsparse.gz"
        sources = ["kernel/build", "kernel/linux"]

        [emulator]
        kernel_package = "kwemu-kernel"
        packages = ["kwemu-decode", "kwemu-kernel"]

        [image]
        layers = "artifacts/layers"
        suites = ["desktop"]
        timed_suites = ["sound"]

        [image.apt_snapshot]
        debian = "20260101T000000Z"
        security = "20260101T060000Z"

        [image.cache]
        directory = "~/.cache/bekernel"
        limit_gib = 16

        [[erofs.package]]
        url = "https://registry.invalid/erofs-utils.deb"
        sha256 = "a0a4efd7c0d321fab7fb1d287659550586fc7aad0cd41c645fe0e3f090ba12ab"
    "#;

    const HASH_A: &str = "a0a4efd7c0d321fab7fb1d287659550586fc7aad0cd41c645fe0e3f090ba12ab";
    const HASH_B: &str = "c161c121f1fad75a4323f94025ef86c2d343e3248d4a9b0ee198150b3e55ceec";

    fn hash(value: &str) -> Sha256Hex {
        Sha256Hex::try_from(value.to_owned()).unwrap()
    }

    fn pins() -> Pins {
        Pins {
            kernel: KernelPins {
                build_id: "603f80190af8".to_owned(),
                sha256: hash(HASH_A),
                smp_sha256: hash(HASH_B),
                emulator_sources_sha256: hash(HASH_A),
                sources: [("kernel/linux/commit".to_owned(), hash(HASH_B))].into(),
            },
            image: ImagePins {
                layers: vec![LayerPin {
                    name: "base".to_owned(),
                    id: "base-0123456789abcdef".to_owned(),
                    size: 1024,
                    sha256: hash(HASH_A),
                }],
            },
        }
    }

    fn rejected(from: &str, to: &str) -> String {
        assert!(SETTINGS.contains(from), "{from}");
        Settings::parse(&SETTINGS.replace(from, to)).unwrap_err().to_string()
    }

    #[test]
    fn parses_the_settings() {
        let settings = Settings::parse(SETTINGS).unwrap();
        assert_eq!(settings.emulator.kernel_package, "kwemu-kernel");
        assert_eq!(settings.kernel.sources.len(), 2);
    }

    #[test]
    fn rejects_keys_it_does_not_know() {
        assert!(
            rejected("abi = \"kernel/abi.json\"", "abi = \"kernel/abi.json\"\nextra = 1").contains("extra")
        );
    }

    #[test]
    fn rejects_paths_that_leave_their_repository_or_read_as_options() {
        for (from, to) in [
            ("script = \"kernel/build/build.sh\"", "script = \"--output=x\""),
            ("\"kernel/abi.json\"", "\"/tmp/abi.json\""),
            ("\"kernel/bekernel.wasm\"", "\"../kernel.wasm\""),
            ("\"artifacts/layers\"", "\"/tmp/layers\""),
            ("\"kernel/parts/initramfs.cpio\"", "\"--require=/tmp/x.js\""),
        ] {
            let message = rejected(from, to);
            assert!(
                message.contains("inside its repository") || message.contains("command option"),
                "{message}"
            );
        }
    }

    #[test]
    fn rejects_desktop_suites_that_read_as_options_or_repeat() {
        for to in
            ["suites = [\"--include-ignored\"]", "suites = [\"desktop\", \"Desktop!\"]", "suites = [\"\"]"]
        {
            let message = rejected("suites = [\"desktop\"]", to);
            assert!(message.contains("not a module name"), "{message}");
        }
        let message = rejected("timed_suites = [\"sound\"]", "timed_suites = [\"desktop\"]");
        assert!(message.contains("listed twice"), "{message}");
    }

    #[test]
    fn reads_the_image_settings_the_build_needs() {
        let image = Settings::parse(SETTINGS).unwrap().image;
        assert_eq!(image.apt_snapshot.debian, "20260101T000000Z");
        assert_eq!(image.apt_snapshot.security, "20260101T060000Z");
        assert_eq!(image.cache.directory, "~/.cache/bekernel");
        assert_eq!(image.cache.limit_gib, 16);
    }

    #[test]
    fn rejects_an_apt_snapshot_that_is_not_a_time_stamp() {
        for stamp in ["20260101", "2026-01-01T000000Z", "20260101T000000Z; reboot", "20260101T0000007"] {
            let error = rejected("debian = \"20260101T000000Z\"", &format!("debian = {stamp:?}"));
            assert!(error.contains("is not a time stamp"), "{stamp}: {error}");
        }
        let error = rejected("security = \"20260101T060000Z\"", "security = \"latest\"");
        assert!(error.contains("security apt snapshot"), "{error}");
    }

    #[test]
    fn rejects_erofs_tools_that_are_not_pinned_downloads_over_https() {
        let error =
            rejected("https://registry.invalid/erofs-utils.deb", "http://registry.invalid/erofs-utils.deb");
        assert!(error.contains("is not fetched over https://"), "{error}");
    }

    #[test]
    fn reads_the_erofs_packages_with_their_hashes() {
        let packages = Settings::parse(SETTINGS).unwrap().erofs.package;
        assert_eq!(packages.len(), 1);
        assert_eq!(packages[0].url, "https://registry.invalid/erofs-utils.deb");
        assert_eq!(packages[0].sha256.as_str(), HASH_A);
    }

    #[test]
    fn rejects_an_image_cache_directory_that_depends_on_the_working_directory() {
        let error = rejected("directory = \"~/.cache/bekernel\"", "directory = \"cache\"");
        assert!(error.contains("image cache directory"), "{error}");
    }

    #[test]
    fn rejects_an_emulator_package_a_command_would_read_as_an_option() {
        let error = rejected("\"kwemu-decode\"", "\"--config=x\"");
        assert!(error.contains("--config=x, which is not a cargo package"), "{error}");
    }

    #[test]
    fn rejects_a_kernel_package_that_is_not_among_the_emulator_packages() {
        let error = rejected("kernel_package = \"kwemu-kernel\"", "kernel_package = \"kwemu-other\"");
        assert!(error.contains("kwemu-other is not among its packages"), "{error}");
    }

    #[test]
    fn rejects_an_emulator_package_named_twice() {
        let error = rejected("[\"kwemu-decode\", \"kwemu-kernel\"]", "[\"kwemu-kernel\", \"kwemu-kernel\"]");
        assert!(error.contains("the package kwemu-kernel twice"), "{error}");
    }

    #[test]
    fn rejects_a_kernel_source_listed_twice() {
        let error = rejected("[\"kernel/build\", \"kernel/linux\"]", "[\"kernel/build\", \"kernel/build\"]");
        assert!(error.contains("kernel/build is listed twice"), "{error}");
    }

    #[test]
    fn stores_the_pins_so_that_they_read_back_the_same() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("build-pins.toml");
        pins().store(&path).unwrap();
        assert_eq!(Pins::load(&path).unwrap(), pins());
    }

    #[test]
    fn names_what_differs_between_the_recorded_and_the_actual_kernel_pins() {
        let recorded = pins().kernel;
        assert_eq!(recorded.differences_to(&recorded.clone()), Vec::<String>::new());
        let mut actual = recorded.clone();
        actual.build_id = "ffffffffffff".to_owned();
        actual.sources.insert("kernel/linux/commit".to_owned(), hash(HASH_A));
        actual.sources.insert("kernel/linux/extra".to_owned(), hash(HASH_A));
        let problems = recorded.differences_to(&actual);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems.iter().any(|problem| problem.contains("kernel build ID")));
        assert!(problems.iter().any(|problem| problem.contains("kernel/linux/commit")));
        assert!(
            problems.iter().any(|problem| problem.contains("kernel/linux/extra is present and not recorded"))
        );
    }

    #[test]
    fn names_a_kernel_source_that_is_no_longer_present() {
        let recorded = pins().kernel;
        let mut actual = recorded.clone();
        actual.sources.clear();
        assert!(recorded.differences_to(&actual)[0].contains("is recorded and no longer present"));
    }
}

use serde::{Deserialize, Serialize};

use crate::{RelativePath, Sha256Hex};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KernelSettings {
    pub bundle: RelativePath,
    pub abi: RelativePath,
    pub smp_abi: RelativePath,
    pub build_script: RelativePath,
    pub initramfs: RelativePath,
    pub datadisk: RelativePath,
    pub sources: Vec<RelativePath>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmulatorSettings {
    pub kernel_package: String,
    pub packages: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AptSnapshot {
    pub debian: String,
    pub security: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageCacheSettings {
    pub directory: String,
    pub limit_gib: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageSettings {
    pub layers: RelativePath,
    pub suites: Vec<String>,
    pub timed_suites: Vec<String>,
    pub apt_snapshot: AptSnapshot,
    pub cache: ImageCacheSettings,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedDownload {
    pub url: String,
    pub sha256: Sha256Hex,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErofsSettings {
    pub package: Vec<PinnedDownload>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub kernel: KernelSettings,
    pub emulator: EmulatorSettings,
    pub image: ImageSettings,
    pub erofs: ErofsSettings,
}

const PACKAGE_PUNCTUATION: [char; 2] = ['-', '_'];
const SNAPSHOT_STAMP_SHAPE: &str = "NNNNNNNNTNNNNNNZ";
const SNAPSHOT_STAMP_DIGIT: char = 'N';
const HOME_PREFIX: &str = "~/";
const ROOT_PREFIX: &str = "/";
const SECURE_URL_PREFIX: &str = "https://";

fn is_package_name(name: &str) -> bool {
    let is_part =
        |character: char| character.is_ascii_alphanumeric() || PACKAGE_PUNCTUATION.contains(&character);
    name.starts_with(|first: char| first.is_ascii_alphabetic()) && name.chars().all(is_part)
}

fn repeated_name<'a>(names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut seen = Vec::new();
    for name in names {
        if seen.contains(&name) {
            return Some(name);
        }
        seen.push(name);
    }
    None
}

impl EmulatorSettings {
    pub(crate) fn problem(&self) -> Option<String> {
        if let Some(package) = self.packages.iter().find(|package| !is_package_name(package)) {
            return Some(format!("the emulator names {package}, which is not a cargo package"));
        }
        if !self.packages.contains(&self.kernel_package) {
            return Some(format!(
                "the emulator kernel package {} is not among its packages",
                self.kernel_package
            ));
        }
        repeated_name(self.packages.iter().map(String::as_str))
            .map(|package| format!("the emulator names the package {package} twice"))
    }
}

fn is_snapshot_stamp(stamp: &str) -> bool {
    stamp.len() == SNAPSHOT_STAMP_SHAPE.len()
        && stamp.chars().zip(SNAPSHOT_STAMP_SHAPE.chars()).all(|(actual, shape)| {
            if shape == SNAPSHOT_STAMP_DIGIT { actual.is_ascii_digit() } else { actual == shape }
        })
}

fn is_suite_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

impl ImageSettings {
    pub(crate) fn problem(&self) -> Option<String> {
        let suites = self.suites.iter().chain(&self.timed_suites);
        if let Some(suite) = suites.clone().find(|suite| !is_suite_name(suite)) {
            return Some(format!(
                "the desktop suite {suite:?} is not a module name of lowercase letters, digits and underscores"
            ));
        }
        if let Some(suite) = repeated_name(suites.map(String::as_str)) {
            return Some(format!("the desktop suite {suite} is listed twice"));
        }
        let stamps = [("debian", &self.apt_snapshot.debian), ("security", &self.apt_snapshot.security)];
        if let Some((archive, stamp)) = stamps.iter().find(|(_, stamp)| !is_snapshot_stamp(stamp)) {
            return Some(format!(
                "the {archive} apt snapshot {stamp:?} is not a time stamp like 20260101T000000Z"
            ));
        }
        let directory = &self.cache.directory;
        (!directory.starts_with(HOME_PREFIX) && !directory.starts_with(ROOT_PREFIX)).then(|| {
            format!("the image cache directory {directory:?} is neither an absolute path nor one below {HOME_PREFIX}")
        })
    }
}

impl ErofsSettings {
    pub(crate) fn problem(&self) -> Option<String> {
        if self.package.is_empty() {
            return Some("the erofs tools list no package".to_owned());
        }
        let insecure = self.package.iter().find(|package| !package.url.starts_with(SECURE_URL_PREFIX));
        insecure.map(|package| {
            format!("the erofs package {} is not fetched over {SECURE_URL_PREFIX}", package.url)
        })
    }
}

impl Settings {
    pub(crate) fn problem(&self) -> Option<String> {
        let sources = self.kernel.sources.iter().map(RelativePath::as_str);
        repeated_name(sources)
            .map(|path| format!("the kernel source {path} is listed twice"))
            .or_else(|| self.emulator.problem())
            .or_else(|| self.image.problem())
            .or_else(|| self.erofs.problem())
    }
}

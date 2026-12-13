use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Download {
    pub url: String,
    pub sha256: String,
    pub file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BaseDistro {
    pub url: String,
    pub sha256: String,
    pub file: String,
    pub image: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vscodium {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErofsBuilder {
    pub erofs_utils_version: String,
    pub label: String,
    pub compression: String,
    pub cluster_bytes: u64,
    pub build_time_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopPins {
    pub base_distro: BaseDistro,
    pub windowing_fix_packages: Vec<Download>,
    pub vscodium: Vscodium,
    pub erofs_builder: ErofsBuilder,
}

const SNAPSHOT_HOST: &str = "https://snapshot.debian.org/archive/debian";
const WINDOWING_SNAPSHOT: &str = "20260811T203611Z";
const DISPLAY_INFO_SNAPSHOT: &str = "20260426T145129Z";
const BYTES_PER_KIB: u64 = 1024;
const FIXED_BUILD_TIME_SECONDS: u64 = 1_767_225_600;
const BASE_DISTRO_URL: &str =
    "https://github.com/pithings/unkernel/releases/download/v0.3.0-261130-3ef745b/debian.erofs";
const BASE_DISTRO_SHA256: &str = "3287d779063081d036e1e616ef0b41c601736ad46ad778ad048644a26eaa7450";
const BASE_DISTRO_FILE: &str = "debian.erofs";
const BASE_DISTRO_IMAGE: &str = "debian-13.7-d52108f96c62d403";
const VSCODIUM_VERSION: &str = "1.143.17232";
const VSCODIUM_SHA256: &str = "7b0c60ea1592287d44669a63ac09092790f05bbd119e3bccc3f94d7722dcef79";
const EROFS_UTILS_VERSION: &str = "1.8.6-1";
const EROFS_LABEL: &str = "kwroot";
const EROFS_COMPRESSION: &str = "zstd,level=15";
const EROFS_CLUSTER_KIB: u64 = 128;

fn pool(snapshot: &str, path: &str) -> String {
    format!("{SNAPSHOT_HOST}/{snapshot}/pool/main/{path}")
}

fn windowing_fix_packages() -> Vec<Download> {
    let windowing = |file: &str, sha256: &str| Download {
        url: pool(WINDOWING_SNAPSHOT, &format!("libx/libxfce4windowing/{file}")),
        sha256: sha256.to_owned(),
        file: file.to_owned(),
    };
    vec![
        windowing(
            "libxfce4windowing-0-0_4.20.7-1_arm64.deb",
            "12748d40ce5b2d450049e715df50856605202c34a7dd2d2dda4d275d59e13208",
        ),
        windowing(
            "libxfce4windowing-common_4.20.7-1_all.deb",
            "0578f9f7b0121a04877e0a461aff85c7d87c0169ff2f70230c3b0f99bfdcd3e2",
        ),
        Download {
            url: pool(DISPLAY_INFO_SNAPSHOT, "libd/libdisplay-info/libdisplay-info3_0.3.0-1%2Bb1_arm64.deb"),
            sha256: "96ada7f7f0cd50abd3bc506d8626b8ac421efa3d53413eaba1837807fcfafa42".to_owned(),
            file: "libdisplay-info3_0.3.0-1+b1_arm64.deb".to_owned(),
        },
    ]
}

fn vscodium() -> Vscodium {
    let file = format!("codium_{VSCODIUM_VERSION}_arm64.deb");
    Vscodium {
        version: VSCODIUM_VERSION.to_owned(),
        url: format!("https://github.com/VSCodium/vscodium/releases/download/{VSCODIUM_VERSION}/{file}"),
        sha256: VSCODIUM_SHA256.to_owned(),
        file,
    }
}

pub fn desktop_pins() -> DesktopPins {
    DesktopPins {
        base_distro: BaseDistro {
            url: BASE_DISTRO_URL.to_owned(),
            sha256: BASE_DISTRO_SHA256.to_owned(),
            file: BASE_DISTRO_FILE.to_owned(),
            image: BASE_DISTRO_IMAGE.to_owned(),
        },
        windowing_fix_packages: windowing_fix_packages(),
        vscodium: vscodium(),
        erofs_builder: ErofsBuilder {
            erofs_utils_version: EROFS_UTILS_VERSION.to_owned(),
            label: EROFS_LABEL.to_owned(),
            compression: EROFS_COMPRESSION.to_owned(),
            cluster_bytes: EROFS_CLUSTER_KIB * BYTES_PER_KIB,
            build_time_seconds: FIXED_BUILD_TIME_SECONDS,
        },
    }
}

impl DesktopPins {
    pub fn local_packages(&self) -> Vec<Download> {
        let vscodium = Download {
            url: self.vscodium.url.clone(),
            sha256: self.vscodium.sha256.clone(),
            file: self.vscodium.file.clone(),
        };
        std::iter::once(vscodium).chain(self.windowing_fix_packages.iter().cloned()).collect()
    }
}

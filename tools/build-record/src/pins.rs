use std::collections::BTreeMap;
use std::fmt::Display;

use serde::{Deserialize, Serialize};

use crate::Sha256Hex;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KernelPins {
    pub build_id: String,
    pub sha256: Sha256Hex,
    pub smp_sha256: Sha256Hex,
    pub emulator_sources_sha256: Sha256Hex,
    pub sources: BTreeMap<String, Sha256Hex>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LayerPin {
    pub name: String,
    pub id: String,
    pub size: u64,
    pub sha256: Sha256Hex,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImagePins {
    pub layers: Vec<LayerPin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pins {
    pub kernel: KernelPins,
    pub image: ImagePins,
}

fn field<T: PartialEq + Display>(name: &str, recorded: &T, actual: &T) -> Option<String> {
    (recorded != actual).then(|| format!("{name} is {actual}, the build record has {recorded}"))
}

fn source_differences(
    recorded: &BTreeMap<String, Sha256Hex>,
    actual: &BTreeMap<String, Sha256Hex>,
) -> Vec<String> {
    let changed = recorded.iter().filter_map(|(file, hash)| match actual.get(file) {
        Some(found) => field(&format!("the hash of the kernel source {file}"), hash, found),
        None => Some(format!("the kernel source {file} is recorded and no longer present")),
    });
    let added = actual
        .keys()
        .filter(|file| !recorded.contains_key(*file))
        .map(|file| format!("the kernel source {file} is present and not recorded"));
    changed.chain(added).collect()
}

impl KernelPins {
    #[must_use]
    pub fn differences_to(&self, actual: &Self) -> Vec<String> {
        let own = [
            field("the kernel build ID", &self.build_id, &actual.build_id),
            field(
                "the hash of the emulator crate sources",
                &self.emulator_sources_sha256,
                &actual.emulator_sources_sha256,
            ),
        ];
        own.into_iter().flatten().chain(source_differences(&self.sources, &actual.sources)).collect()
    }
}

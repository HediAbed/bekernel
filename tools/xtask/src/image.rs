use std::io::Write;
use std::path::Path;
use std::time::Instant;

use build_record::Pins;

use crate::desktop_layout::desktop_layout;
use crate::desktop_pins::desktop_pins;
use crate::image_build::{self, ImageRequest};
use crate::image_cache::StateCache;
use crate::layer_identity::format_uuid;
use crate::layer_pack;
use crate::workspace::{PINS_FILE, Workspace};
use crate::{XtaskError, erofs_tools, host, layer_manifest};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheUse {
    Reuse,
    Ignore,
}

pub fn build_into(
    workspace: &Workspace,
    work: &Path,
    layers: &Path,
    cache_use: CacheUse,
    out: &mut impl Write,
) -> Result<(), XtaskError> {
    host::generate(workspace)?;
    let cache = StateCache::open(&workspace.settings.image.cache)?;
    cache.prepare()?;
    let erofs_tools = erofs_tools::ensure_installed(&cache, &workspace.settings.erofs.package)?;
    let started = Instant::now();
    let rebuild = cache_use == CacheUse::Ignore;
    let request = ImageRequest { work, layers, erofs_tools: &erofs_tools, cache: cache.directory(), rebuild };
    image_build::build_layers(workspace, &request, out)?;
    cache.evict()?;
    writeln!(out, "the image build took {} s", started.elapsed().as_secs())?;
    Ok(())
}

pub fn build(workspace: &Workspace, cache_use: CacheUse, out: &mut impl Write) -> Result<(), XtaskError> {
    let layers = workspace.layers_directory();
    build_into(workspace, &workspace.image_work_directory(), &layers, cache_use, out)?;
    let manifest = layer_manifest::read(&layers)?;
    for layer in &manifest.layers {
        writeln!(out, "{} {} {} bytes sha256 {}", layer.name, layer.id, layer.size, layer.sha256)?;
    }
    let pins = Pins { kernel: workspace.pins.kernel.clone(), image: layer_manifest::pins_of(&manifest)? };
    pins.store(&workspace.pins_file())?;
    writeln!(out, "recorded {} layers in {PINS_FILE}", manifest.layers.len())?;
    Ok(())
}

pub fn pack_layer(
    tools: &Path,
    directory: &Path,
    archive: &str,
    image: &str,
    digest: &str,
) -> Result<(), XtaskError> {
    let uuid = format_uuid(digest, &desktop_layout().uuid_group_lengths);
    layer_pack::pack(tools, &desktop_pins().erofs_builder, directory, archive, image, &uuid)
}

pub fn layer_problems(workspace: &Workspace) -> Result<Vec<String>, XtaskError> {
    layer_manifest::problems(&workspace.layers_directory(), &workspace.pins.image)
}

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use build_record::{LayerEntry, Sha256Hex};

use crate::build_jobs::{self, GuestCommand, VmJob, VmMount};
use crate::desktop_layout::{DesktopLayout, desktop_layout};
use crate::desktop_pins::{DesktopPins, desktop_pins};
use crate::layer_identity::format_uuid;
use crate::layer_keys::{self, KeyInputs};
use crate::layer_manifest;
use crate::layer_pack;
use crate::workspace::Workspace;
use crate::{XtaskError, download, files, inputs, process};

const CACHE_PREFIX: &str = "layer-";
const MACHINE_DIRECTORY: &str = "machine";
const DOWNLOAD_DIRECTORY: &str = "downloads";
const OUTPUT_DIRECTORY: &str = "output";
const DATA_DISK_FILE: &str = "build-data.img";
const LOWER_DIRECTORY_PREFIX: &str = "lowers-";
const ARCHIVE_SUFFIX: &str = "tar";
const LISTING_DEADLINE: Duration = Duration::from_mins(30);
const BASE_LAYER: &str = "base";
const DESKTOP_LAYER: &str = "desktop";
const CHROMIUM_LAYER: &str = "chromium";
const VSCODIUM_LAYER: &str = "vscodium";
const OURS_LAYER: &str = "ours";
const WARM_UP_LAYER: &str = "warm-up";
const MACHINE_DESCRIPTION: &str = "machine description";

pub struct ImageRequest<'a> {
    pub work: &'a Path,
    pub layers: &'a Path,
    pub erofs_tools: &'a Path,
    pub cache: &'a Path,
    pub rebuild: bool,
}

struct Paths {
    machine: PathBuf,
    data_disk: PathBuf,
    downloads: PathBuf,
    output: PathBuf,
}

impl Paths {
    fn under(work: &Path) -> Self {
        let machine = work.join(MACHINE_DIRECTORY);
        Self {
            data_disk: machine.join(DATA_DISK_FILE),
            output: machine.join(OUTPUT_DIRECTORY),
            downloads: work.join(DOWNLOAD_DIRECTORY),
            machine,
        }
    }
}

struct Recipe {
    name: &'static str,
    commands: Vec<GuestCommand>,
    below: Option<&'static str>,
    warm_up_checked: bool,
}

struct Layer {
    entry: LayerEntry,
    key: String,
}

struct Build<'a, W: Write> {
    workspace: &'a Workspace,
    request: &'a ImageRequest<'a>,
    paths: Paths,
    pins: DesktopPins,
    layout: DesktopLayout,
    started: Instant,
    out: &'a mut W,
}

fn guest_command(file: &str, arguments: Vec<String>) -> GuestCommand {
    GuestCommand { file: file.to_owned(), args: arguments }
}

impl<W: Write> Build<'_, W> {
    fn log(&mut self, step: &str) -> Result<(), XtaskError> {
        writeln!(self.out, "[desktop {} s] {step}", self.started.elapsed().as_secs())?;
        Ok(())
    }

    fn downloaded(&self, file: &str) -> String {
        format!("{}/{file}", self.layout.mounts.downloads)
    }

    fn recipes(&self) -> Vec<Recipe> {
        let snapshot = &self.workspace.settings.image.apt_snapshot;
        let stamps = || vec![snapshot.debian.clone(), snapshot.security.clone()];
        let commands = &self.layout.commands;
        let mut desktop_arguments = stamps();
        desktop_arguments
            .extend(self.pins.windowing_fix_packages.iter().map(|package| self.downloaded(&package.file)));
        let mut vscodium_arguments = stamps();
        vscodium_arguments.push(self.downloaded(&self.pins.vscodium.file));
        vec![
            Recipe {
                name: DESKTOP_LAYER,
                commands: vec![guest_command(&commands.install_desktop_packages, desktop_arguments)],
                below: None,
                warm_up_checked: false,
            },
            Recipe {
                name: CHROMIUM_LAYER,
                commands: vec![guest_command(&commands.install_chromium, stamps())],
                below: None,
                warm_up_checked: false,
            },
            Recipe {
                name: VSCODIUM_LAYER,
                commands: vec![guest_command(&commands.install_vscodium, vscodium_arguments)],
                below: None,
                warm_up_checked: false,
            },
            Recipe {
                name: OURS_LAYER,
                commands: vec![guest_command(
                    &commands.install_desktop,
                    vec![self.layout.distro_name.clone()],
                )],
                below: None,
                warm_up_checked: false,
            },
            Recipe {
                name: WARM_UP_LAYER,
                commands: vec![guest_command(&commands.run_warm_up, Vec::new())],
                below: Some(VSCODIUM_LAYER),
                warm_up_checked: true,
            },
        ]
    }

    fn machine_description(&self) -> Result<String, XtaskError> {
        serde_json::to_string(&self.layout)
            .map_err(|source| XtaskError::JobMessage { job: MACHINE_DESCRIPTION.to_owned(), source })
    }

    fn layer_key(&self, name: &str, below: &str, machine: &str) -> Result<String, XtaskError> {
        let guest = self.workspace.desktop_guest_directory();
        let inputs = KeyInputs {
            root: &self.workspace.root,
            guest: &guest,
            pins: &self.pins,
            snapshot: &self.workspace.settings.image.apt_snapshot,
            distro_name: &self.layout.distro_name,
            machine,
        };
        match name {
            DESKTOP_LAYER => layer_keys::desktop_key(below, &inputs),
            CHROMIUM_LAYER => layer_keys::chromium_key(below, &inputs),
            VSCODIUM_LAYER => layer_keys::vscodium_key(below, &inputs),
            OURS_LAYER => layer_keys::ours_key(below, &inputs),
            _ => layer_keys::warm_up_key(below, &inputs),
        }
    }

    fn short_key<'k>(&self, key: &'k str) -> &'k str {
        &key[..self.layout.layer_id_hash_length]
    }

    fn cache_file(&self, name: &str, key: &str) -> String {
        format!("{CACHE_PREFIX}{name}-{}.{}", self.short_key(key), self.layout.layer_file_suffix)
    }

    fn cache_path(&self, file: &str) -> PathBuf {
        self.request.cache.join(file)
    }

    fn entry_of(&self, name: &str, key: &str, file: &str) -> Result<LayerEntry, XtaskError> {
        let path = self.cache_path(file);
        let size = fs::metadata(&path).map_err(XtaskError::io(&path))?.len();
        Ok(LayerEntry {
            name: name.to_owned(),
            id: format!("{name}-{}", self.short_key(key)),
            file: file.to_owned(),
            size,
            sha256: inputs::file_sha256(&path)?.to_string(),
        })
    }

    fn base_layer(&self) -> Result<Layer, XtaskError> {
        let base = &self.pins.base_distro;
        let file = format!("{CACHE_PREFIX}{BASE_LAYER}-{}.{}", base.image, self.layout.layer_file_suffix);
        let target = self.cache_path(&file);
        files::copy_file(&self.paths.downloads.join(&base.file), &target)?;
        let size = fs::metadata(&target).map_err(XtaskError::io(&target))?.len();
        let entry = LayerEntry {
            name: BASE_LAYER.to_owned(),
            id: base.image.clone(),
            file,
            size,
            sha256: base.sha256.clone(),
        };
        Ok(Layer { entry, key: layer_keys::base_key(&self.pins)? })
    }

    fn fetch_inputs(&mut self) -> Result<(), XtaskError> {
        let base = self.pins.base_distro.clone();
        self.log(&format!("preparing the {} base image", base.image))?;
        self.fetch(&base.url, &base.sha256, &base.file)?;
        for package in self.pins.local_packages() {
            self.log(&format!("preparing {}", package.file))?;
            self.fetch(&package.url, &package.sha256, &package.file)?;
        }
        Ok(())
    }

    fn fetch(&self, url: &str, sha256: &str, file: &str) -> Result<(), XtaskError> {
        fs::create_dir_all(&self.paths.downloads).map_err(XtaskError::io(&self.paths.downloads))?;
        download::ensure_verified(
            url,
            &Sha256Hex::try_from(sha256.to_owned())?,
            &self.paths.downloads.join(file),
        )
    }

    fn lower_directory(&self, name: &str, lowers: &[Layer]) -> Result<PathBuf, XtaskError> {
        let directory = self.paths.machine.join(format!("{LOWER_DIRECTORY_PREFIX}{name}"));
        files::recreate_directory(&directory)?;
        for lower in lowers {
            let link = directory.join(&lower.entry.file);
            std::os::unix::fs::symlink(self.cache_path(&lower.entry.file), &link)
                .map_err(XtaskError::io(&link))?;
        }
        layer_manifest::write(&directory, lowers.iter().map(|lower| lower.entry.clone()).collect())?;
        Ok(directory)
    }

    fn archive_paths(&self, archive: &Path) -> Result<Vec<String>, XtaskError> {
        let archive_name = archive.to_string_lossy();
        let listing = process::tool(
            &self.paths.output,
            process::TAR,
            &["--list", "--file", &archive_name],
            LISTING_DEADLINE,
        )?;
        Ok(listing.lines().map(|path| path.strip_suffix('/').unwrap_or(path).to_owned()).collect())
    }

    fn check_warm_up(&self, archive: &Path) -> Result<(), XtaskError> {
        let violations = layer_keys::warm_up_violations(&self.archive_paths(archive)?);
        if violations.is_empty() { Ok(()) } else { Err(XtaskError::WarmUpViolations(violations.join(", "))) }
    }

    fn mounts(&self) -> Vec<VmMount> {
        let mount =
            |guest: &str, host: PathBuf, read_only| VmMount { guest: guest.to_owned(), host, read_only };
        vec![
            mount(&self.layout.mounts.source, self.workspace.desktop_guest_directory(), true),
            mount(&self.layout.mounts.downloads, self.paths.downloads.clone(), true),
            mount(&self.layout.mounts.output, self.paths.output.clone(), false),
        ]
    }

    fn vm_job(&self, recipe: &Recipe, lowers: PathBuf) -> VmJob {
        let archive = format!("{}/{}.{ARCHIVE_SUFFIX}", self.layout.mounts.output, recipe.name);
        let export = guest_command(&self.layout.commands.export, vec![recipe.name.to_owned(), archive]);
        let mut commands = Vec::new();
        for command in &recipe.commands {
            commands.push(guest_command(&command.file, command.args.clone()));
        }
        commands.push(export);
        VmJob {
            data_disk: self.paths.data_disk.clone(),
            data_disk_bytes: self.layout.build_data_disk_bytes,
            layers: lowers,
            mounts: self.mounts(),
            machine: self.layout.machine.clone(),
            commands,
            sync: self.layout.commands.sync.clone(),
            power_off: self.layout.commands.power_off.clone(),
        }
    }

    fn build_layer(&mut self, recipe: &Recipe, key: &str, lowers: &[Layer]) -> Result<String, XtaskError> {
        self.log(&format!("building the layer {}", recipe.name))?;
        let directory = self.lower_directory(recipe.name, lowers)?;
        files::recreate_directory(&self.paths.output)?;
        let log = build_jobs::run_vm_job(self.workspace, &self.vm_job(recipe, directory.clone()))?;
        write!(self.out, "{log}")?;
        let archive = self.paths.output.join(format!("{}.{ARCHIVE_SUFFIX}", recipe.name));
        files::require_regular_file(&archive)?;
        if recipe.warm_up_checked {
            self.check_warm_up(&archive)?;
        }
        let file = self.cache_file(recipe.name, key);
        self.log(&format!("packing the layer {}", recipe.name))?;
        let uuid = format_uuid(key, &self.layout.uuid_group_lengths);
        let archive_name = format!("{}.{ARCHIVE_SUFFIX}", recipe.name);
        layer_pack::pack(
            self.request.erofs_tools,
            &self.pins.erofs_builder,
            &self.paths.output,
            &archive_name,
            &file,
            &uuid,
        )?;
        let packed = self.paths.output.join(&file);
        let target = self.cache_path(&file);
        fs::rename(&packed, &target).map_err(XtaskError::io(&packed))?;
        fs::remove_dir_all(&directory).map_err(XtaskError::io(&directory))?;
        Ok(file)
    }

    fn mark_used(&self, file: &str) -> Result<(), XtaskError> {
        let path = self.cache_path(file);
        let cached = File::options().write(true).open(&path).map_err(XtaskError::io(&path))?;
        cached.set_modified(SystemTime::now()).map_err(XtaskError::io(&path))
    }

    fn cached_layer(
        &mut self,
        recipe: &Recipe,
        key: &str,
        lowers: &[Layer],
    ) -> Result<LayerEntry, XtaskError> {
        let file = self.cache_file(recipe.name, key);
        if !self.request.rebuild && self.cache_path(&file).is_file() {
            self.log(&format!("using the layer {} from the cache", recipe.name))?;
            self.mark_used(&file)?;
        } else {
            self.build_layer(recipe, key, lowers)?;
        }
        self.entry_of(recipe.name, key, &file)
    }

    fn publish(&self, layers: &[Layer]) -> Result<(), XtaskError> {
        let directory = self.request.layers;
        fs::create_dir_all(directory).map_err(XtaskError::io(directory))?;
        let suffix = &self.layout.layer_file_suffix;
        let published: Vec<LayerEntry> =
            layers.iter().map(|layer| layer_manifest::content_addressed(&layer.entry, suffix)).collect();
        for (layer, address) in layers.iter().zip(&published) {
            let target = directory.join(&address.file);
            if target.exists() {
                fs::remove_file(&target).map_err(XtaskError::io(&target))?;
            }
            let source = self.cache_path(&layer.entry.file);
            if fs::hard_link(&source, &target).is_err() {
                fs::copy(&source, &target).map_err(XtaskError::io(&source))?;
            }
        }
        for item in fs::read_dir(directory).map_err(XtaskError::io(directory))? {
            let path = item.map_err(XtaskError::io(directory))?.path();
            let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            let kept =
                name == build_record::MANIFEST_FILE || published.iter().any(|layer| layer.file == name);
            if !kept {
                fs::remove_file(&path).map_err(XtaskError::io(&path))?;
            }
        }
        layer_manifest::write(directory, published)
    }

    fn run(&mut self) -> Result<(), XtaskError> {
        fs::create_dir_all(&self.paths.machine).map_err(XtaskError::io(&self.paths.machine))?;
        fs::create_dir_all(self.request.cache).map_err(XtaskError::io(self.request.cache))?;
        self.fetch_inputs()?;
        let machine = self.machine_description()?;
        let mut layers = vec![self.base_layer()?];
        let mut keys: BTreeMap<&str, String> = BTreeMap::from([(BASE_LAYER, layers[0].key.clone())]);
        for recipe in self.recipes() {
            let below_name =
                recipe.below.unwrap_or_else(|| layers.last().map_or(BASE_LAYER, |layer| &layer.entry.name));
            let below = keys.get(below_name).map_or("", String::as_str);
            let key = self.layer_key(recipe.name, below, &machine)?;
            keys.insert(recipe.name, key.clone());
            let entry = self.cached_layer(&recipe, &key, &layers)?;
            layers.push(Layer { entry, key });
        }
        self.publish(&layers)
    }
}

pub fn build_layers(
    workspace: &Workspace,
    request: &ImageRequest,
    out: &mut impl Write,
) -> Result<(), XtaskError> {
    let started = Instant::now();
    let pins = desktop_pins();
    let layout = desktop_layout();
    let mut build =
        Build { workspace, request, paths: Paths::under(request.work), pins, layout, started, out };
    build.run()
}

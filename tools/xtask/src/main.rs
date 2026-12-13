mod archive;
mod bridge;
mod browser_jobs;
mod bsdiff;
mod build_jobs;
mod bundle;
mod capture;
mod changes;
mod check_names;
mod checks;
mod comments;
mod desktop_layout;
mod desktop_pins;
mod download;
mod erofs_tools;
mod files;
mod group;
mod host;
mod image;
mod image_build;
mod image_cache;
mod image_compare;
mod inputs;
mod kernel;
mod kernel_bundle;
mod kernel_imports;
mod kernel_jobs;
mod kernel_newest;
mod kernel_toolchain;
mod layer_identity;
mod layer_keys;
mod layer_listing;
mod layer_manifest;
mod layer_pack;
mod layout;
mod linux_patches;
mod linux_pin;
mod linux_release;
mod linux_tree;
mod load;
mod loader_core;
mod loader_interface;
mod markdown_links;
mod module_index;
mod numbers;
mod numeric;
mod process;
mod proofs;
mod release;
mod remap_tables;
mod repository;
mod rules;
mod rust_scope;
mod rust_source;
mod script;
mod select;
mod site;
mod smp_patch;
mod source;
mod steps;
mod suffix_array;
mod tree_listing;
mod tree_merge;
mod waiting;
mod workspace;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use build_record::{RecordError, ValueError};
use clap::{Parser, Subcommand};
use kernel_abi::AbiError;

use crate::select::Selection;
use crate::workspace::Workspace;

const DEFAULT_PORT: u16 = 7317;

#[derive(Debug, thiserror::Error)]
pub enum XtaskError {
    #[error(transparent)]
    Record(#[from] RecordError),
    #[error(transparent)]
    Abi(#[from] AbiError),
    #[error(transparent)]
    Value(#[from] ValueError),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{program} could not be run: {source}")]
    Spawn { program: String, source: io::Error },
    #[error("{program} failed:\n{output}")]
    Tool { program: String, output: String },
    #[error("{program} did not finish within {deadline:?}:\n{output}")]
    TimedOut { program: String, deadline: Duration, output: String },
    #[error("the interrupt handler could not be installed: {0}")]
    Interrupt(io::Error),
    #[error("the output of {program} could not be read")]
    OutputLost { program: String },
    #[error("the cargo metadata is not valid: {0}")]
    Metadata(serde_json::Error),
    #[error("the boot report is not valid: {0}")]
    BootReport(serde_json::Error),
    #[error("the system load {0:?} does not contain three load averages")]
    LoadAverage(String),
    #[error("the path of the image cache starts with ~/, but the HOME variable is not set")]
    NoHomeDirectory,
    #[error("the file list of the image is not valid: {0}")]
    TreeListing(String),
    #[error("the layer manifest is not valid: {0}")]
    LayerManifest(serde_json::Error),
    #[error("the build job {job} sent or received an invalid message: {source}")]
    JobMessage { job: String, source: serde_json::Error },
    #[error("{0} is not a regular file. The build may have replaced it with a link")]
    NotRegularFile(PathBuf),
    #[error("the warm-up created files that are not part of its layer key: {0}")]
    WarmUpViolations(String),
    #[error("the kernel file is not valid: {0}")]
    KernelFormat(String),
    #[error("the kernel file is not valid: {0}")]
    Image(#[from] kernel_image::ImageError),
    #[error("the layer manifest does not contain any layers")]
    LayerManifestEmpty,
    #[error("the built image {} has no file name", .0.display())]
    BuiltImageName(PathBuf),
    #[error(
        "the browser {program} was not found or is not executable. Set BEKERNEL_BROWSER to a Chrome or Chromium executable"
    )]
    BrowserMissing { program: String },
    #[error("the browser report is not valid: {0}")]
    BrowserReport(serde_json::Error),
    #[error("the browser tests failed:\n{0}")]
    BrowserProblems(String),
    #[error("the cargo workspace has no package {0}")]
    UnknownPackage(String),
    #[error("the rebuilt kernel file differs from the current kernel file: {0}")]
    KernelDiffers(String),
    #[error("the imports or exports of the rebuilt kernel file differ from the recorded list:\n{0}")]
    AbiChanged(String),
    #[error("the banner of the rebuilt kernel does not contain a build ID")]
    NoBuildId,
    #[error("{} contains {value:?}, expected {expected}", .file.display())]
    PinFile { file: PathBuf, value: String, expected: &'static str },
    #[error("{} exists and is not an empty directory", .0.display())]
    TreeDirectoryTaken(PathBuf),
    #[error("{} does not contain any commits after {base}", .tree.display())]
    NoPatchCommits { tree: PathBuf, base: String },
    #[error("{repository} does not contain any Linux release tags")]
    NoReleases { repository: String },
    #[error("kernel/linux specifies the commit {pinned} for {version}, but {repository} contains {listed}")]
    PinDisagrees { repository: String, version: String, pinned: String, listed: String },
    #[error("the workspace root could not be found")]
    NoWorkspaceRoot,
    #[error("{0} checks failed")]
    ChecksFailed(usize),
    #[error("the images have {0} differences")]
    ImagesDiffer(usize),
    #[error("{0} proof steps failed")]
    ProofsFailed(usize),
    #[error("the proof tools are missing or have a wrong version:\n{0}")]
    ProofToolsMissing(String),
    #[error("a loader interface file is not valid: {0}")]
    LoaderInterface(String),
    #[error("the host bridge module is not valid: {0}")]
    Bridge(String),
    #[error("the loader core module is not valid: {0}")]
    LoaderCore(String),
    #[error("the layout data is not valid: {0}")]
    LayoutData(String),
    #[error("the generated layout text could not be written: {0}")]
    LayoutWrite(#[from] std::fmt::Error),
    #[error("the result could not be printed: {0}")]
    Print(#[from] io::Error),
    #[error("the SHA-256 checksum of {url} is {actual}, expected {expected}")]
    ToolDownload { url: String, expected: String, actual: String },
}

impl XtaskError {
    fn io(path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_owned();
        move |source| Self::Io { path, source }
    }
}

#[derive(Debug, Parser)]
#[command(about = "Build and test bekernel", arg_required_else_help = true)]
struct Arguments {
    #[command(subcommand)]
    command: Task,
}

#[derive(Debug, Subcommand)]
enum Task {
    #[command(about = "Run the checks that are affected by the changes since main")]
    Check {
        #[arg(long, help = "Run all checks")]
        all: bool,
    },
    #[command(about = "Build the web page")]
    Site,
    #[command(about = "Build the web page and start the backend")]
    Serve {
        #[arg(long, default_value_t = DEFAULT_PORT, help = "TCP port of the backend")]
        port: u16,
    },
    #[command(about = "Run the desktop tests if they are affected by the changes since main")]
    DesktopTests {
        #[arg(long, help = "Always run the desktop tests")]
        all: bool,
    },
    #[command(about = "Run the browser tests")]
    Browser,
    #[command(about = "Build the changed layers of the desktop image and record their checksums")]
    Desktop {
        #[arg(long, help = "Rebuild all layers except the downloaded base layer")]
        no_cache: bool,
    },
    #[command(about = "Compare the files of two images")]
    CompareImages {
        #[arg(help = "Image file or directory of layers")]
        first: PathBuf,
        #[arg(help = "Image file or directory of layers")]
        second: PathBuf,
        #[arg(long, help = "Include files that differ in every build, such as caches")]
        strict: bool,
    },
    #[command(about = "Run the release checks")]
    Release,
    #[command(about = "Create the release archive")]
    Archive,
    #[command(about = "Build the kernel file")]
    Kernel {
        #[arg(long, help = "Compare the new kernel file with the current kernel file")]
        verify: bool,
        #[arg(long, help = "Replace the current kernel file and record its checksums")]
        record: bool,
        #[arg(
            long,
            conflicts_with_all = ["verify", "record"],
            help = "Build a kernel file with counters for the JIT compiler"
        )]
        counters: bool,
    },
    #[command(about = "Check whether the patches apply to the newest Linux release")]
    KernelNewest,
    #[command(about = "Create a Linux source tree with the patches as commits")]
    KernelTree {
        #[arg(help = "Directory for the source tree, which must be new or empty")]
        directory: PathBuf,
    },
    #[command(about = "Replace the patch files with the commits of a source tree")]
    KernelPatches {
        #[arg(help = "Source tree created by kernel-tree")]
        directory: PathBuf,
    },
    #[command(about = "Record the imports and exports of the kernel file")]
    Abi,
    #[command(hide = true, about = "Create a layer from a tar archive")]
    PackLayer { tools: PathBuf, directory: PathBuf, archive: String, image: String, digest: String },
    #[command(hide = true, about = "List the files of images or layers")]
    ListTrees { tools: PathBuf, output: PathBuf, sources: Vec<PathBuf> },
    #[command(about = "Generate the Rust code for the CPU state from emulator/state/layout.toml")]
    Layout,
    #[command(about = "Run the formal proofs")]
    Proofs,
}

fn selection_of_changes(workspace: &Workspace, out: &mut impl Write) -> Result<Selection, XtaskError> {
    match changes::since_main(&workspace.root) {
        Ok(paths) if paths.is_empty() => {
            writeln!(out, "no changes since main")?;
            Ok(select::select(&paths, &workspace.package_graph))
        }
        Ok(paths) => {
            writeln!(out, "{} files changed since main", paths.len())?;
            Ok(select::select(&paths, &workspace.package_graph))
        }
        Err(error) => {
            writeln!(out, "the changes since main could not be determined ({error}), nothing is skipped")?;
            Ok(Selection::everything())
        }
    }
}

fn check(workspace: &mut Workspace, all: bool, out: &mut impl Write) -> Result<(), XtaskError> {
    let selection = if all { Selection::everything() } else { selection_of_changes(workspace, out)? };
    if selection.is_empty() {
        writeln!(out, "skipped: use --all to run all checks")?;
        return Ok(());
    }
    workspace.unit_test_scope = selection.unit_test_scope().clone();
    match steps::run_steps(workspace, &checks::CHECKS, |name| selection.includes(name), out)? {
        0 => Ok(()),
        failed => Err(XtaskError::ChecksFailed(failed)),
    }
}

fn desktop_tests(workspace: &Workspace, all: bool, out: &mut impl Write) -> Result<(), XtaskError> {
    let selection = if all { Selection::everything() } else { selection_of_changes(workspace, out)? };
    if !selection.desktop_tests() && workspace.trial_kernel.is_none() {
        writeln!(out, "skipped: the changes do not affect the desktop tests, use --all to run them")?;
        return Ok(());
    }
    host::generate(workspace)?;
    write!(out, "{}", process::desktop_tests(workspace, &erofs_tools::for_workspace(workspace)?)?)?;
    Ok(())
}

fn compare_images(
    workspace: &Workspace,
    first: &Path,
    second: &Path,
    strict: bool,
    out: &mut impl Write,
) -> Result<(), XtaskError> {
    let differences = image_compare::compare(workspace, first, second, strict)?;
    for difference in &differences {
        writeln!(out, "{difference}")?;
    }
    writeln!(out, "{} differences", differences.len())?;
    if differences.is_empty() { Ok(()) } else { Err(XtaskError::ImagesDiffer(differences.len())) }
}

fn browser(workspace: &Workspace, out: &mut impl Write) -> Result<(), XtaskError> {
    match load::Load::read() {
        Ok(load) => writeln!(out, "{}", load.describe("start"))?,
        Err(error) => writeln!(out, "the system load at the start could not be read: {error}")?,
    }
    let report = checks::read_browser_report(&checks::browser_report(workspace)?)?;
    writeln!(out, "{}", report.summary)?;
    match load::Load::read() {
        Ok(load) => writeln!(out, "{}", load.describe("end"))?,
        Err(error) => writeln!(out, "the system load at the end could not be read: {error}")?,
    }
    if report.problems.is_empty() {
        Ok(())
    } else {
        Err(XtaskError::BrowserProblems(report.problems.join("\n")))
    }
}

fn record_abis(workspace: &Workspace, out: &mut impl Write) -> Result<(), XtaskError> {
    host::generate(workspace)?;
    for (name, abi) in checks::write_abis(workspace)? {
        let (imports, exports) = (abi.imports.len(), abi.exports.len());
        writeln!(out, "{name}: recorded {imports} imports and {exports} exports")?;
    }
    Ok(())
}

fn kernel_task(
    workspace: &Workspace,
    verify: bool,
    record: bool,
    out: &mut impl Write,
) -> Result<(), XtaskError> {
    let built = kernel::build(workspace, false)?;
    kernel::report(&built, out)?;
    kernel::check_abis(workspace, &built, out)?;
    if verify {
        kernel::verify(workspace, &built, out)?;
    }
    if record {
        kernel::record(workspace, &built, out)?;
    }
    Ok(())
}

fn run(task: &Task, out: &mut impl Write) -> Result<(), XtaskError> {
    group::stop_trees_on_interrupt().map_err(XtaskError::Interrupt)?;
    let mut workspace = Workspace::locate()?;
    match task {
        Task::Check { all } => check(&mut workspace, *all, out),
        Task::Site => {
            writeln!(out, "built the web page in {}", site::generate(&workspace)?.display())?;
            Ok(())
        }
        Task::Serve { port } => Err(process::serve(&workspace, &site::generate(&workspace)?, *port)),
        Task::DesktopTests { all } => desktop_tests(&workspace, *all, out),
        Task::Browser => browser(&workspace, out),
        Task::Desktop { no_cache } => {
            let cache_use = if *no_cache { image::CacheUse::Ignore } else { image::CacheUse::Reuse };
            image::build(&workspace, cache_use, out)
        }
        Task::CompareImages { first, second, strict } => {
            compare_images(&workspace, first, second, *strict, out)
        }
        Task::Release => release::run(&workspace, out),
        Task::Archive => archive::build(&workspace, out),
        Task::Kernel { counters: true, .. } => kernel::build_counting(&workspace, out),
        Task::Kernel { verify, record, counters: false } => kernel_task(&workspace, *verify, *record, out),
        Task::KernelNewest => kernel_newest::run(&workspace, out),
        Task::KernelTree { directory } => linux_tree::kernel_tree(&workspace, directory, out),
        Task::KernelPatches { directory } => linux_patches::kernel_patches(&workspace, directory, out),
        Task::Abi => record_abis(&workspace, out),
        Task::PackLayer { tools, directory, archive, image, digest } => {
            image::pack_layer(tools, directory, archive, image, digest)
        }
        Task::ListTrees { tools, output, sources } => {
            let sources: Vec<&Path> = sources.iter().map(PathBuf::as_path).collect();
            layer_listing::write_listings(&workspace, tools, output, &sources)
        }
        Task::Layout => {
            layout::generate(&workspace)?;
            writeln!(out, "generated the Rust code for the CPU state")?;
            Ok(())
        }
        Task::Proofs => proofs::run(&workspace, out),
    }
}

fn main() -> ExitCode {
    let arguments = Arguments::parse();
    let mut out = io::stdout().lock();
    match run(&arguments.command, &mut out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "{error}");
            ExitCode::FAILURE
        }
    }
}

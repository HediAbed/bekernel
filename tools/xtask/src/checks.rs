use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use build_record::{ImagePins, LayerPin, sha256_hex};
use kernel_abi::{KernelAbi, read_abi};
use serde::Deserialize;

use crate::check_names as names;
use crate::kernel_imports;
use crate::rust_scope::Scope;
use crate::source::{Language, language};
use crate::steps::{Problems, Step};
use crate::workspace::{KernelImage, WASM_TARGET, Workspace};
use crate::{
    XtaskError, browser_jobs, files, host, image, inputs, layer_manifest, layout, loader_interface,
    markdown_links, process, repository, rules, site, waiting,
};

const WORKSPACE: &str = "--workspace";
const LOCKED: &str = "--locked";
const QUIET: &str = "--quiet";
const FORMAT_CHECK: [&str; 3] = ["fmt", "--all", "--check"];
const ARGUMENT_SEPARATOR: &str = "--";
const DENY: &str = "--deny";
const WARNINGS: &str = "warnings";
const DENY_WARNINGS: [&str; 3] = [ARGUMENT_SEPARATOR, DENY, WARNINGS];
const LINT: [&str; 8] =
    ["clippy", WORKSPACE, "--all-targets", LOCKED, QUIET, ARGUMENT_SEPARATOR, DENY, WARNINGS];
const DEVICE_KIT_PACKAGE: &str = "device-kit";
const PACKAGE_FLAG: &str = "--package";
const EXECUTOR_PACKAGE: &str = "kwemu-executor";
const FEATURES_FLAG: &str = "--features";
const MULTI_CPU_FEATURE: &str = "multi-cpu";
const TARGET_FLAG: &str = "--target";
const DEVICE_LINT: [&str; 5] = ["clippy", LOCKED, QUIET, TARGET_FLAG, WASM_TARGET];
const UNIT_TESTS: [&str; 3] = ["test", LOCKED, QUIET];
const DEPENDENCY_POLICY: [&str; 2] = ["deny", "check"];
const WAITS_WHILE_LOADING: &str =
    "a host module uses top-level await, and a browser worker that imports it can miss its start message";

pub const CHECKS: [(&str, Step); 15] = [
    (names::FORMATTING, formatting),
    (names::LINTS, lints),
    (names::DEVICE_LINTS, device_lints),
    (names::UNIT_TESTS, unit_tests),
    (names::REPOSITORY_RULES, repository_rules),
    (names::DEPENDENCY_POLICY, dependency_policy),
    (names::HOST_BUILD, host_build),
    (names::DEVICE_TESTS, device_tests),
    (names::KERNEL_IMPORTS, kernel_imports),
    (names::LOADER_INTERFACE, loader_interface),
    (names::KERNEL_BUILD_ID, kernel_build_id),
    (names::KERNEL_SOURCES, kernel_sources),
    (names::KERNEL_CHECKSUMS, kernel_checksums),
    (names::ABI_RECORDS, abi_records),
    (names::IMAGE_BOOTS, desktop_image_boots),
];

fn passed<T>(_: T) -> Problems {
    Vec::new()
}

fn formatting(workspace: &Workspace) -> Result<Problems, XtaskError> {
    process::cargo(&workspace.root, &FORMAT_CHECK).map(passed)
}

fn lints(workspace: &Workspace) -> Result<Problems, XtaskError> {
    process::cargo(&workspace.root, &LINT).map(passed)
}

fn device_lint_packages() -> Vec<&'static str> {
    let mut packages = vec![DEVICE_KIT_PACKAGE];
    packages.extend(host::LINKED_PACKAGES);
    packages
}

fn device_lint_arguments(packages: &[&str]) -> Vec<String> {
    let selected = packages.iter().flat_map(|package| [PACKAGE_FLAG, package]);
    let arguments = DEVICE_LINT.iter().copied().chain(selected).chain(DENY_WARNINGS);
    arguments.map(str::to_owned).collect()
}

fn device_lints(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let arguments = device_lint_arguments(&device_lint_packages());
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    process::cargo(&workspace.root, &arguments).map(passed)
}

fn unit_test_arguments(scope: &Scope) -> Vec<String> {
    UNIT_TESTS.iter().map(|argument| (*argument).to_owned()).chain(scope.cargo_arguments()).collect()
}

fn executor_multi_cpu_arguments() -> Vec<&'static str> {
    UNIT_TESTS
        .iter()
        .copied()
        .chain([PACKAGE_FLAG, EXECUTOR_PACKAGE, FEATURES_FLAG, MULTI_CPU_FEATURE])
        .collect()
}

fn unit_tests(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let arguments = unit_test_arguments(&workspace.unit_test_scope);
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    process::cargo(&workspace.root, &arguments)?;
    if workspace.unit_test_scope.covers(EXECUTOR_PACKAGE) {
        process::cargo(&workspace.root, &executor_multi_cpu_arguments())?;
    }
    Ok(Vec::new())
}

fn dependency_policy(workspace: &Workspace) -> Result<Problems, XtaskError> {
    process::cargo(&workspace.root, &DEPENDENCY_POLICY).map(passed)
}

fn report_problems(report: &str) -> Result<Problems, XtaskError> {
    read_browser_report(report).map(|report| report.problems)
}

fn device_tests(workspace: &Workspace) -> Result<Problems, XtaskError> {
    report_problems(&browser_jobs::device_tests(workspace)?)
}

fn waiting_problems(module: &str, content: &str) -> Problems {
    match waiting::wait_lines(module, content) {
        Ok(lines) => {
            lines.into_iter().map(|line| format!("{module}:{line}: {WAITS_WHILE_LOADING}")).collect()
        }
        Err(error) => vec![error.to_string()],
    }
}

fn host_modules_that_wait(host: &Path) -> Result<Problems, XtaskError> {
    let mut problems = Vec::new();
    for file in files::files_below(host)? {
        let module = file.strip_prefix(host).unwrap_or(&file).to_string_lossy().into_owned();
        if language(&module) == Some(Language::Script) {
            let content = fs::read_to_string(&file).map_err(XtaskError::io(&file))?;
            problems.extend(waiting_problems(&module, &content));
        }
    }
    Ok(problems)
}

fn host_build(workspace: &Workspace) -> Result<Problems, XtaskError> {
    host::generate(workspace)?;
    host_modules_that_wait(&workspace.host_directory())
}

fn text_of(path: &Path) -> Result<Option<String>, XtaskError> {
    match fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8(bytes).ok()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(source) => Err(XtaskError::Io { path: path.to_owned(), source }),
    }
}

pub fn content_problems(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let files = repository::files(&workspace.root)?;
    let mut problems = rules::path_problems(&files);
    let mut documents = Vec::new();
    for file in &files {
        let Some(content) = text_of(&workspace.root.join(file))? else { continue };
        problems.extend(rules::content_problems(file, &content));
        if markdown_links::is_markdown(file) {
            documents.push((file.clone(), content));
        }
    }
    problems.extend(markdown_links::problems(&files, &documents));
    Ok(problems)
}

fn repository_rules(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let mut problems = content_problems(workspace)?;
    problems.extend(layout::problems(workspace)?);
    Ok(problems)
}

fn loader_interface(workspace: &Workspace) -> Result<Problems, XtaskError> {
    loader_interface::problems(workspace)
}

fn kernel_imports(workspace: &Workspace) -> Result<Problems, XtaskError> {
    kernel_imports::problems(workspace)
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, XtaskError> {
    fs::read(path).map_err(XtaskError::io(path))
}

fn per_kernel(
    workspace: &Workspace,
    check: impl Fn(&KernelImage) -> Result<Problems, XtaskError>,
) -> Result<Problems, XtaskError> {
    let mut problems = Vec::new();
    for kernel in workspace.kernels() {
        problems.extend(check(&kernel)?.into_iter().map(|problem| format!("{}: {problem}", kernel.name)));
    }
    Ok(problems)
}

fn kernel_build_id(workspace: &Workspace) -> Result<Problems, XtaskError> {
    inputs::build_id_problems(workspace)
}

fn kernel_sources(workspace: &Workspace) -> Result<Problems, XtaskError> {
    inputs::problems(workspace)
}

fn pin_problems(actual: &str, pinned: &str) -> Problems {
    if actual == pinned {
        Vec::new()
    } else {
        vec![format!("the SHA-256 checksum is {actual}, expected {pinned}")]
    }
}

fn kernel_checksums(workspace: &Workspace) -> Result<Problems, XtaskError> {
    per_kernel(workspace, |kernel| Ok(pin_problems(&sha256_hex(&read_bytes(&kernel.file)?), &kernel.sha256)))
}

fn abi_records(workspace: &Workspace) -> Result<Problems, XtaskError> {
    per_kernel(workspace, |kernel| {
        let actual = read_abi(&read_bytes(&kernel.file)?)?;
        let document = fs::read_to_string(&kernel.abi).map_err(XtaskError::io(&kernel.abi))?;
        let differences = KernelAbi::from_json(&document)?.differences_to(&actual)?;
        Ok(differences.iter().map(ToString::to_string).collect())
    })
}

#[derive(Debug, Deserialize)]
struct BootReport {
    layers: Vec<String>,
}

const LAYER_REPORT_SEPARATOR: char = ':';
const ID_SEPARATOR: char = '-';
const UNNAMED_LAYER: &str = "layer";
const BOTTOM_POSITION: usize = 0;

fn layer_matches(reported: &str, pinned: &LayerPin, position: usize, bottom_identity: &str) -> bool {
    let Some((name, identity)) = reported.split_once(LAYER_REPORT_SEPARATOR) else { return false };
    if position == BOTTOM_POSITION {
        return name == format!("{UNNAMED_LAYER}{position}") && identity == bottom_identity;
    }
    let digest_start = pinned.id.rsplit_once(ID_SEPARATOR).map_or("", |(_, digest)| digest);
    name == pinned.name && !digest_start.is_empty() && identity.starts_with(digest_start)
}

fn layer_report_problems(
    report: &str,
    pinned: &ImagePins,
    bottom_identity: &str,
) -> Result<Problems, XtaskError> {
    let report: BootReport = serde_json::from_str(report).map_err(XtaskError::BootReport)?;
    let expected: Vec<&LayerPin> = pinned.layers.iter().rev().collect();
    let agrees = report.layers.len() == expected.len()
        && report.layers.iter().zip(&expected).enumerate().all(|(index, (reported, pin))| {
            layer_matches(reported, pin, expected.len() - 1 - index, bottom_identity)
        });
    Ok(if agrees {
        Vec::new()
    } else {
        vec![format!(
            "the desktop uses the layers {:?}, expected {:?}",
            report.layers,
            expected_ids(&expected)
        )]
    })
}

fn expected_ids(pinned: &[&LayerPin]) -> Vec<String> {
    pinned.iter().map(|pin| pin.id.clone()).collect()
}

fn desktop_image_boots(workspace: &Workspace) -> Result<Problems, XtaskError> {
    let mut problems = image::layer_problems(workspace)?;
    let bottom_identity = layer_manifest::bottom_identity(&workspace.layers_directory())?;
    problems.extend(layer_report_problems(
        &process::boot(workspace)?,
        &workspace.pins.image,
        &bottom_identity,
    )?);
    Ok(problems)
}

#[derive(Debug, Deserialize)]
pub struct BrowserReport {
    pub problems: Problems,
    pub summary: String,
}

pub fn browser_report(workspace: &Workspace) -> Result<String, XtaskError> {
    browser_jobs::browser_run(workspace, &site::generate(workspace)?)
}

pub fn read_browser_report(report: &str) -> Result<BrowserReport, XtaskError> {
    serde_json::from_str(report).map_err(XtaskError::BrowserReport)
}

pub fn write_abis(workspace: &Workspace) -> Result<Vec<(&'static str, KernelAbi)>, XtaskError> {
    let mut written = Vec::new();
    for kernel in workspace.kernels() {
        let abi = read_abi(&read_bytes(&kernel.file)?)?;
        fs::write(&kernel.abi, abi.to_json()?).map_err(XtaskError::io(&kernel.abi))?;
        written.push((kernel.name, abi));
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "0123456789abcdef0123456789abcdef";
    const BOTTOM: &str = "fedcba9876543210fedcba9876543210";

    fn pinned(names: &[&str]) -> ImagePins {
        let hash = build_record::Sha256Hex::try_from(sha256_hex(b"layer")).unwrap();
        let layers = names
            .iter()
            .map(|name| LayerPin {
                name: (*name).to_owned(),
                id: format!("{name}-{}", &DIGEST[..16]),
                size: 1,
                sha256: hash.clone(),
            })
            .collect();
        ImagePins { layers }
    }

    fn report(layers: &[&str]) -> String {
        format!(r#"{{"layers":{},"bootMs":600}}"#, serde_json::to_string(layers).unwrap())
    }

    fn problems_of(reported: &[String], pins: &ImagePins) -> Problems {
        let reported: Vec<&str> = reported.iter().map(String::as_str).collect();
        layer_report_problems(&report(&reported), pins, BOTTOM).unwrap()
    }

    #[test]
    fn accepts_the_pinned_layers_as_the_guest_reports_them_top_first() {
        let reported = [format!("ours:{DIGEST}"), format!("layer0:{BOTTOM}")];
        assert_eq!(problems_of(&reported, &pinned(&["base", "ours"])), Vec::<String>::new());
    }

    #[test]
    fn reports_a_layer_with_another_id_or_another_order_or_a_missing_layer() {
        let pins = pinned(&["base", "ours"]);
        let other = format!("ours:ffff{}", &DIGEST[4..]);
        for reported in [
            vec![other.clone(), format!("layer0:{BOTTOM}")],
            vec![format!("layer0:{BOTTOM}"), format!("ours:{DIGEST}")],
            vec![format!("ours:{DIGEST}")],
        ] {
            assert_eq!(problems_of(&reported, &pins).len(), 1, "{reported:?}");
        }
    }

    #[test]
    fn reports_a_bottom_layer_that_is_not_the_one_the_host_serves() {
        let reported = [format!("ours:{DIGEST}"), format!("layer0:{DIGEST}")];
        assert_eq!(problems_of(&reported, &pinned(&["base", "ours"])).len(), 1);
    }

    #[test]
    fn refuses_a_report_it_cannot_read() {
        assert!(matches!(
            layer_report_problems("booted", &pinned(&["base"]), BOTTOM),
            Err(XtaskError::BootReport(_))
        ));
    }

    #[test]
    fn lints_the_device_packages_for_the_wasm_target() {
        let arguments = device_lint_arguments(&["device-kit", "device-input"]);
        assert_eq!(
            arguments.join(" "),
            "clippy --locked --quiet --target wasm32-unknown-unknown --package device-kit --package device-input -- --deny warnings"
        );
    }

    #[test]
    fn lints_the_device_kit_and_every_linked_package_once() {
        let packages = device_lint_packages();
        assert_eq!(packages[0], DEVICE_KIT_PACKAGE);
        for package in host::LINKED_PACKAGES {
            assert_eq!(packages.iter().filter(|listed| **listed == package).count(), 1);
        }
    }

    #[test]
    fn reports_a_kernel_with_another_checksum() {
        assert_eq!(pin_problems("aa", "aa"), Vec::<String>::new());
        assert_eq!(pin_problems("aa", "bb"), vec!["the SHA-256 checksum is aa, expected bb"]);
    }

    #[test]
    fn reads_text_and_skips_binary_and_deleted_files() {
        let directory = tempfile::tempdir().unwrap();
        let text = directory.path().join("a.rs");
        let binary = directory.path().join("kernel.wasm");
        fs::write(&text, "fn a() {}\n").unwrap();
        fs::write(&binary, [0_u8, 159, 146, 150]).unwrap();
        assert_eq!(text_of(&text).unwrap().as_deref(), Some("fn a() {}\n"));
        assert_eq!(text_of(&binary).unwrap(), None);
        assert_eq!(text_of(&directory.path().join("deleted.rs")).unwrap(), None);
    }

    #[test]
    fn fails_on_a_file_it_cannot_read() {
        let directory = tempfile::tempdir().unwrap();
        assert!(matches!(text_of(directory.path()), Err(XtaskError::Io { .. })));
    }
}

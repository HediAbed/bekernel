use std::collections::BTreeSet;
use std::path::Path;

use crate::check_names::{
    ABI_RECORDS, DEPENDENCY_POLICY, DEVICE_LINTS, DEVICE_TESTS, FORMATTING, HOST_BUILD, IMAGE_BOOTS,
    KERNEL_BUILD_ID, KERNEL_CHECKSUMS, KERNEL_IMPORTS, KERNEL_SOURCES, LINTS, LOADER_INTERFACE,
    REPOSITORY_RULES, UNIT_TESTS,
};
use crate::checks::CHECKS;
use crate::rust_scope::{PackageGraph, Scope};

#[derive(Debug, Clone, Copy)]
enum Pattern {
    Under(&'static str),
    Extension(&'static str),
    Name(&'static str),
    Exact(&'static str),
}

#[derive(Debug, Clone, Copy)]
enum Effect {
    Only { checks: &'static [&'static str], desktop_tests: bool },
    RustSource,
    EmbeddedIn(&'static str),
    Everything,
}

#[derive(Debug)]
struct Rule {
    patterns: &'static [Pattern],
    effect: Effect,
}

const EVERY_CHANGE: [&str; 1] = [REPOSITORY_RULES];
const NEEDS_GENERATED_HOST: [&str; 5] =
    [DEVICE_TESTS, KERNEL_IMPORTS, KERNEL_CHECKSUMS, ABI_RECORDS, IMAGE_BOOTS];

const fn only(checks: &'static [&'static str], desktop_tests: bool) -> Effect {
    Effect::Only { checks, desktop_tests }
}

const NOTHING_EXTRA: Effect = only(&[], false);
const RUST_SOURCE_CHECKS: [&str; 3] = [FORMATTING, LINTS, UNIT_TESTS];
const RUST_MANIFEST: Effect =
    only(&[FORMATTING, LINTS, UNIT_TESTS, DEPENDENCY_POLICY, DEVICE_LINTS, HOST_BUILD], true);
const DEVICE_SOURCE: Effect =
    only(&[DEVICE_LINTS, HOST_BUILD, DEVICE_TESTS, KERNEL_IMPORTS, IMAGE_BOOTS], true);
const LOADER_FILES: Effect = only(&[LOADER_INTERFACE, HOST_BUILD, DEVICE_TESTS, KERNEL_IMPORTS], false);
const SHARED_HOST_SOURCE: Effect =
    only(&[DEVICE_LINTS, LOADER_INTERFACE, HOST_BUILD, DEVICE_TESTS, KERNEL_IMPORTS, IMAGE_BOOTS], true);
const BROWSER_HOST_SOURCE: Effect =
    only(&[DEVICE_LINTS, LOADER_INTERFACE, HOST_BUILD, DEVICE_TESTS, KERNEL_IMPORTS], false);
const PAGE_ONLY_HOST: Effect = only(&[HOST_BUILD], false);
const KERNEL_RECORD: Effect = only(
    &[
        KERNEL_BUILD_ID,
        KERNEL_SOURCES,
        KERNEL_CHECKSUMS,
        ABI_RECORDS,
        KERNEL_IMPORTS,
        HOST_BUILD,
        IMAGE_BOOTS,
    ],
    true,
);
const VM_HOST_SOURCE: Effect = only(&[IMAGE_BOOTS], true);
const KERNEL_INPUTS: Effect = only(&[KERNEL_SOURCES], false);
const KERNEL_START_UP: Effect =
    only(&[KERNEL_BUILD_ID, KERNEL_SOURCES, KERNEL_CHECKSUMS, ABI_RECORDS], false);
const DESKTOP_RECIPE: Effect = only(&[HOST_BUILD, IMAGE_BOOTS], true);
const DESKTOP_BUILD_SCRIPTS: Effect = only(&[HOST_BUILD, IMAGE_BOOTS], true);
const BROWSER_SCENARIOS: Effect = Effect::EmbeddedIn(BROWSER_CRATE_SOURCE);
const HOST_TEST_HARNESS: Effect = only(&[DEVICE_TESTS], false);
const BROWSER_DRIVER: Effect = only(&[DEVICE_TESTS], false);
const DEVICE_TEST_SOURCE: Effect = only(&[DEVICE_LINTS, LOADER_INTERFACE, DEVICE_TESTS], false);
const DESKTOP_TEST_FILES: Effect = only(&[], true);
const SHARED_VECTORS: Effect = only(&[UNIT_TESTS, DEVICE_TESTS], false);
const CHECK_SCRIPTS: Effect = only(&[HOST_BUILD, KERNEL_IMPORTS], false);

const BROWSER_CRATE_SOURCE: &str = "tools/browser/src/lib.rs";

const RULES: &[Rule] = &[
    Rule { patterns: &[Pattern::Extension("rs")], effect: Effect::RustSource },
    Rule { patterns: &[Pattern::Name("Cargo.toml")], effect: RUST_MANIFEST },
    Rule {
        patterns: &[
            Pattern::Exact("Cargo.lock"),
            Pattern::Exact("rust-toolchain.toml"),
            Pattern::Exact("build.toml"),
            Pattern::Under(".cargo"),
            Pattern::Under("tools/xtask"),
            Pattern::Under("tools/build-record"),
            Pattern::Under("tools/kernel-abi"),
        ],
        effect: Effect::Everything,
    },
    Rule { patterns: &[Pattern::Exact("deny.toml")], effect: only(&[DEPENDENCY_POLICY], false) },
    Rule { patterns: &[Pattern::Exact("rustfmt.toml")], effect: only(&[FORMATTING], false) },
    Rule { patterns: &[Pattern::Exact("clippy.toml")], effect: only(&[LINTS, DEVICE_LINTS], false) },
    Rule {
        patterns: &[
            Pattern::Exact("hax.toml"),
            Pattern::Exact("LICENSE"),
            Pattern::Exact("REUSE.toml"),
            Pattern::Exact("README.md"),
            Pattern::Exact("CONTRIBUTING.md"),
            Pattern::Under("LICENSES"),
            Pattern::Under("docs"),
            Pattern::Exact(".gitignore"),
            Pattern::Under("proofs"),
            Pattern::Under("tools/server"),
        ],
        effect: NOTHING_EXTRA,
    },
    Rule { patterns: &[Pattern::Under("tools/browser")], effect: BROWSER_DRIVER },
    Rule { patterns: &[Pattern::Under("tools/vm-host")], effect: VM_HOST_SOURCE },
    Rule { patterns: &[Pattern::Under("tools/desktop-tests")], effect: DESKTOP_TEST_FILES },
    Rule { patterns: &[Pattern::Under("devices")], effect: DEVICE_SOURCE },
    Rule { patterns: &[Pattern::Under("host/loader")], effect: LOADER_FILES },
    Rule { patterns: &[Pattern::Under("host/core")], effect: SHARED_HOST_SOURCE },
    Rule {
        patterns: &[
            Pattern::Under("host/browser"),
            Pattern::Under("host/machine"),
            Pattern::Under("host/cpu"),
            Pattern::Under("host/worklet"),
            Pattern::Under("host/page/src"),
            Pattern::Exact("host/page/Cargo.toml"),
            Pattern::Exact("host/build.rs"),
        ],
        effect: BROWSER_HOST_SOURCE,
    },
    Rule { patterns: &[Pattern::Under("emulator")], effect: KERNEL_INPUTS },
    Rule {
        patterns: &[Pattern::Under("host/page"), Pattern::Exact("host/index.html")],
        effect: PAGE_ONLY_HOST,
    },
    Rule { patterns: &[Pattern::Under("tests/browser")], effect: BROWSER_SCENARIOS },
    Rule { patterns: &[Pattern::Under("tests/harness")], effect: HOST_TEST_HARNESS },
    Rule { patterns: &[Pattern::Under("host/tests")], effect: DEVICE_TEST_SOURCE },
    Rule { patterns: &[Pattern::Under("tests/checks")], effect: CHECK_SCRIPTS },
    Rule { patterns: &[Pattern::Under("tests/vectors")], effect: SHARED_VECTORS },
    Rule {
        patterns: &[
            Pattern::Exact("kernel/bekernel.wasm"),
            Pattern::Exact("kernel/abi.json"),
            Pattern::Exact("kernel/abi-smp.json"),
            Pattern::Exact("build-pins.toml"),
        ],
        effect: KERNEL_RECORD,
    },
    Rule {
        patterns: &[
            Pattern::Under("kernel/build"),
            Pattern::Under("kernel/linker"),
            Pattern::Under("kernel/linux"),
            Pattern::Under("kernel/patches"),
            Pattern::Under("kernel/parts"),
        ],
        effect: KERNEL_INPUTS,
    },
    Rule { patterns: &[Pattern::Under("kernel/initramfs")], effect: KERNEL_START_UP },
    Rule { patterns: &[Pattern::Under("desktop/guest")], effect: DESKTOP_RECIPE },
    Rule { patterns: &[Pattern::Under("desktop/build")], effect: DESKTOP_BUILD_SCRIPTS },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    checks: BTreeSet<&'static str>,
    desktop_tests: bool,
    unit_test_scope: Scope,
}

fn every_check() -> BTreeSet<&'static str> {
    CHECKS.iter().map(|(name, _)| *name).collect()
}

fn matches(pattern: Pattern, path: &str) -> bool {
    let path = Path::new(path);
    match pattern {
        Pattern::Under(directory) => path.starts_with(directory),
        Pattern::Extension(extension) => path.extension().is_some_and(|found| found == extension),
        Pattern::Name(name) => path.file_name().is_some_and(|found| found == name),
        Pattern::Exact(file) => path == Path::new(file),
    }
}

fn effects_of(path: &str) -> Vec<Effect> {
    RULES
        .iter()
        .filter(|rule| rule.patterns.iter().any(|pattern| matches(*pattern, path)))
        .map(|rule| rule.effect)
        .collect()
}

impl Selection {
    #[must_use]
    pub fn everything() -> Self {
        Self { checks: every_check(), desktop_tests: true, unit_test_scope: Scope::Everything }
    }

    fn nothing() -> Self {
        Self { checks: BTreeSet::new(), desktop_tests: false, unit_test_scope: Scope::nothing() }
    }

    #[must_use]
    pub fn includes(&self, check: &str) -> bool {
        self.checks.contains(check)
    }

    #[must_use]
    pub fn desktop_tests(&self) -> bool {
        self.desktop_tests
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty() && !self.desktop_tests
    }

    #[must_use]
    pub fn unit_test_scope(&self) -> &Scope {
        &self.unit_test_scope
    }

    fn add(&mut self, checks: &[&'static str], desktop_tests: bool) {
        self.checks.extend(checks.iter().copied());
        self.desktop_tests |= desktop_tests;
        if checks.contains(&UNIT_TESTS) {
            self.unit_test_scope.include(Scope::Everything);
        }
    }

    fn add_rust_source(&mut self, path: &str, graph: &PackageGraph) {
        self.checks.extend(RUST_SOURCE_CHECKS);
        self.unit_test_scope.include(graph.affected_by(path));
    }

    fn add_generated_host_when_needed(&mut self) {
        if NEEDS_GENERATED_HOST.iter().any(|check| self.checks.contains(check)) {
            self.checks.insert(HOST_BUILD);
        }
    }
}

#[must_use]
pub fn select(changed: &[String], graph: &PackageGraph) -> Selection {
    if changed.is_empty() {
        return Selection::nothing();
    }
    let mut selection = Selection::nothing();
    selection.add(&EVERY_CHANGE, false);
    for path in changed {
        let effects = effects_of(path);
        if effects.is_empty() {
            return Selection::everything();
        }
        for effect in effects {
            match effect {
                Effect::Everything => return Selection::everything(),
                Effect::Only { checks, desktop_tests } => selection.add(checks, desktop_tests),
                Effect::RustSource => selection.add_rust_source(path, graph),
                Effect::EmbeddedIn(source) => selection.add_rust_source(source, graph),
            }
        }
    }
    selection.add_generated_host_when_needed();
    selection
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use super::*;

    const ROOT: &str = "/work";

    fn graph() -> PackageGraph {
        let directories: BTreeMap<String, PathBuf> = [
            ("kwemu-state", "/work/emulator/state"),
            ("kwemu-decode", "/work/emulator/decode"),
            ("kwemu-interp", "/work/emulator/interp"),
            ("bekernel-server", "/work/tools/server"),
            ("bekernel-browser", "/work/tools/browser"),
            ("device-kit", "/work/devices/kit"),
            ("device-input", "/work/devices/input"),
        ]
        .into_iter()
        .map(|(name, directory)| (name.to_owned(), PathBuf::from(directory)))
        .collect();
        let edges = [
            ("kwemu-decode", "kwemu-state"),
            ("kwemu-interp", "kwemu-decode"),
            ("kwemu-interp", "kwemu-state"),
            ("device-input", "device-kit"),
        ];
        let mut dependencies: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (package, dependency) in edges {
            dependencies.entry(package.to_owned()).or_default().insert(dependency.to_owned());
        }
        PackageGraph::new(Path::new(ROOT), &directories, &dependencies)
    }

    fn selected(paths: &[&str]) -> Selection {
        select(&paths.iter().map(|path| (*path).to_owned()).collect::<Vec<_>>(), &graph())
    }

    fn packages(names: &[&str]) -> Scope {
        Scope::Packages(names.iter().map(|name| (*name).to_owned()).collect())
    }

    fn names(selection: &Selection) -> Vec<&'static str> {
        CHECKS.iter().map(|(name, _)| *name).filter(|name| selection.includes(name)).collect()
    }

    #[test]
    fn an_empty_change_runs_nothing() {
        assert!(select(&[], &graph()).is_empty());
        assert!(!selected(&["LICENSE"]).is_empty());
    }

    #[test]
    fn a_path_no_rule_names_runs_everything() {
        assert_eq!(selected(&["host/page/style.css", "notes/unknown.txt"]), Selection::everything());
        assert_eq!(selected(&["host/brand-new-directory/a.txt"]), Selection::everything());
        assert_eq!(selected(&["unknown.toml"]), Selection::everything());
    }

    #[test]
    fn the_checker_and_the_build_settings_run_everything() {
        for path in [
            "tools/xtask/src/main.rs",
            "build.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            ".cargo/config.toml",
        ] {
            assert_eq!(selected(&[path]), Selection::everything(), "{path}");
        }
    }

    #[test]
    fn a_rust_file_runs_the_unit_tests_of_its_package_and_of_those_that_depend_on_it() {
        assert_eq!(selected(&["emulator/interp/src/lib.rs"]).unit_test_scope(), &packages(&["kwemu-interp"]));
        assert_eq!(
            selected(&["emulator/state/src/lib.rs"]).unit_test_scope(),
            &packages(&["kwemu-state", "kwemu-decode", "kwemu-interp"])
        );
        assert_eq!(
            selected(&["devices/kit/src/guest.rs", "devices/input/src/device.rs"]).unit_test_scope(),
            &packages(&["device-kit", "device-input"])
        );
    }

    fn emulator_graph() -> PackageGraph {
        let names = ["kwemu-mmu", "kwemu-jit", "kwemu-interp", "kwemu-executor"];
        let directories: BTreeMap<String, PathBuf> = names
            .iter()
            .map(|name| ((*name).to_owned(), PathBuf::from(format!("/work/emulator/{}", &name[6..]))))
            .collect();
        let mut dependencies: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (package, dependency) in [
            ("kwemu-jit", "kwemu-mmu"),
            ("kwemu-interp", "kwemu-mmu"),
            ("kwemu-executor", "kwemu-jit"),
            ("kwemu-executor", "kwemu-interp"),
            ("kwemu-executor", "kwemu-mmu"),
        ] {
            dependencies.entry(package.to_owned()).or_default().insert(dependency.to_owned());
        }
        PackageGraph::new(Path::new(ROOT), &directories, &dependencies)
    }

    #[test]
    fn a_change_under_the_jit_the_interpreter_or_the_mmu_runs_the_executor() {
        for path in ["emulator/jit/src/member.rs", "emulator/interp/src/run.rs", "emulator/mmu/src/walk.rs"] {
            let selection = select(&[path.to_owned()], &emulator_graph());
            assert!(selection.unit_test_scope().covers("kwemu-executor"), "{path}");
        }
    }

    #[test]
    fn several_rust_files_run_the_unit_tests_of_every_package_they_name() {
        let selection = selected(&["emulator/interp/src/lib.rs", "tools/server/src/range.rs"]);
        assert_eq!(selection.unit_test_scope(), &packages(&["bekernel-server", "kwemu-interp"]));
    }

    #[test]
    fn a_manifest_or_the_lock_file_runs_the_unit_tests_of_every_package() {
        for path in ["emulator/interp/Cargo.toml", "Cargo.toml", "Cargo.lock"] {
            assert_eq!(selected(&[path]).unit_test_scope(), &Scope::Everything, "{path}");
        }
        let with_a_leaf = selected(&["emulator/interp/src/lib.rs", "devices/kit/Cargo.toml"]);
        assert_eq!(with_a_leaf.unit_test_scope(), &Scope::Everything);
    }

    #[test]
    fn a_rust_file_no_package_owns_runs_the_unit_tests_of_every_package() {
        assert_eq!(selected(&["proofs/loose/src/lib.rs"]).unit_test_scope(), &Scope::Everything);
    }

    #[test]
    fn a_change_that_is_no_rust_runs_no_unit_test() {
        let selection = selected(&["host/page/style.css", "desktop/guest/packages"]);
        assert!(!selection.includes(UNIT_TESTS));
        assert_eq!(selection.unit_test_scope(), &Scope::nothing());
    }

    #[test]
    fn a_page_file_runs_the_host_checks_and_not_the_desktop_tests() {
        let selection = selected(&["host/page/style.css"]);
        assert_eq!(names(&selection), vec![REPOSITORY_RULES, HOST_BUILD]);
        assert!(!selection.desktop_tests());
    }

    #[test]
    fn a_loader_file_runs_the_interface_check_and_what_loads_the_host_but_not_the_desktop_tests() {
        let selection = selected(&["host/loader/start.js"]);
        for check in [LOADER_INTERFACE, HOST_BUILD, DEVICE_TESTS, KERNEL_IMPORTS] {
            assert!(selection.includes(check), "{check}");
        }
        assert!(!selection.desktop_tests());
    }

    #[test]
    fn a_shared_host_source_file_runs_the_desktop_tests_and_one_for_the_browser_alone_does_not() {
        let shared = selected(&["host/core/src/input.rs"]);
        assert!(shared.includes(LOADER_INTERFACE) && shared.includes(UNIT_TESTS) && shared.desktop_tests());
        let browser = selected(&["host/machine/src/abi.rs"]);
        assert!(browser.includes(LOADER_INTERFACE) && browser.includes(DEVICE_LINTS));
        assert!(!browser.desktop_tests());
    }

    #[test]
    fn a_guest_settings_file_runs_the_image_boot_and_the_desktop_tests() {
        let selection = selected(&["desktop/guest/system/etc/default/desktop"]);
        assert_eq!(names(&selection), vec![REPOSITORY_RULES, HOST_BUILD, IMAGE_BOOTS]);
        assert!(selection.desktop_tests());
    }

    #[test]
    fn an_emulator_file_runs_the_rust_checks_and_the_recorded_source_check_only() {
        let selection = selected(&["emulator/interp/src/lib.rs"]);
        assert_eq!(names(&selection), vec![FORMATTING, LINTS, UNIT_TESTS, REPOSITORY_RULES, KERNEL_SOURCES]);
        assert!(!selection.desktop_tests());
    }

    #[test]
    fn a_kernel_patch_or_pin_runs_the_recorded_source_check_only() {
        for path in [
            "kernel/patches/linux/0001-kernel-Allow-arch-specific-panic-handling.patch",
            "kernel/linux/version",
        ] {
            let selection = selected(&[path]);
            assert_eq!(names(&selection), vec![REPOSITORY_RULES, KERNEL_SOURCES], "{path}");
            assert!(!selection.desktop_tests(), "{path}");
        }
    }

    #[test]
    fn a_device_file_runs_the_device_checks_and_the_desktop_tests() {
        let selection = selected(&["devices/input/src/device.rs"]);
        for check in [DEVICE_LINTS, DEVICE_TESTS, HOST_BUILD, FORMATTING, IMAGE_BOOTS] {
            assert!(selection.includes(check), "{check}");
        }
        assert!(selection.desktop_tests());
    }

    #[test]
    fn a_rebuilt_kernel_runs_the_kernel_record_checks_and_the_desktop_tests() {
        let selection = selected(&["kernel/bekernel.wasm", "build-pins.toml"]);
        for check in
            [KERNEL_BUILD_ID, KERNEL_SOURCES, KERNEL_CHECKSUMS, ABI_RECORDS, KERNEL_IMPORTS, IMAGE_BOOTS]
        {
            assert!(selection.includes(check), "{check}");
        }
        assert!(selection.desktop_tests());
    }

    #[test]
    fn a_server_source_file_never_runs_the_desktop_tests() {
        let selection = selected(&["tools/server/src/range.rs", "tools/server/tests/integration/serve.rs"]);
        assert_eq!(names(&selection), vec![FORMATTING, LINTS, UNIT_TESTS, REPOSITORY_RULES]);
        assert!(!selection.desktop_tests());
    }

    #[test]
    fn a_browser_driver_source_file_runs_the_checks_that_drive_the_browser_and_never_the_desktop_tests() {
        let selection = selected(&["tools/browser/src/chrome.rs"]);
        for check in [FORMATTING, LINTS, UNIT_TESTS, DEVICE_TESTS, HOST_BUILD] {
            assert!(selection.includes(check), "{check}");
        }
        assert!(!selection.desktop_tests());
    }

    #[test]
    fn a_vm_host_source_file_runs_the_boot_check_and_the_desktop_tests() {
        let selection = selected(&["tools/vm-host/src/scheduler.rs"]);
        assert_eq!(
            names(&selection),
            vec![FORMATTING, LINTS, UNIT_TESTS, REPOSITORY_RULES, HOST_BUILD, IMAGE_BOOTS]
        );
        assert!(selection.desktop_tests());
    }

    #[test]
    fn a_desktop_suite_source_file_runs_the_desktop_tests_and_the_rust_checks() {
        let selection = selected(&["tools/desktop-tests/tests/desktop/memory.rs"]);
        assert_eq!(names(&selection), vec![FORMATTING, LINTS, UNIT_TESTS, REPOSITORY_RULES]);
        assert!(selection.desktop_tests());
    }

    #[test]
    fn test_files_run_the_checks_that_run_them() {
        let browser = selected(&["tests/browser/page/area-hash.js"]);
        assert_eq!(names(&browser), vec![FORMATTING, LINTS, UNIT_TESTS, REPOSITORY_RULES]);
        assert_eq!(browser.unit_test_scope(), &packages(&["bekernel-browser"]));
        let harness = selected(&["tests/harness/rust.js"]);
        assert!(harness.includes(DEVICE_TESTS) && harness.includes(HOST_BUILD));
        let device_tests = selected(&["host/tests/src/pages.rs"]);
        assert!(device_tests.includes(DEVICE_TESTS) && device_tests.includes(DEVICE_LINTS));
        assert!(!device_tests.desktop_tests());
        let vectors = selected(&["tests/vectors/clipboard-frames.json"]);
        assert!(vectors.includes(UNIT_TESTS) && vectors.includes(DEVICE_TESTS));
        assert!(!vectors.desktop_tests());
    }

    #[test]
    fn several_paths_run_the_union_of_what_each_runs() {
        let selection = selected(&["host/page/style.css", "emulator/interp/src/lib.rs"]);
        for check in [HOST_BUILD, KERNEL_SOURCES, LINTS] {
            assert!(selection.includes(check), "{check}");
        }
        assert!(selected(&["host/page/style.css", "desktop/guest/packages"]).desktop_tests());
    }

    #[test]
    fn the_repository_rules_run_for_every_change() {
        for path in [
            "LICENSE",
            "LICENSES/MIT.txt",
            "REUSE.toml",
            "README.md",
            "docs/build.md",
            "proofs/state/lean/State.lean",
            "deny.toml",
            "hax.toml",
        ] {
            let selection = selected(&[path]);
            assert!(selection.includes(REPOSITORY_RULES), "{path}");
        }
    }

    #[test]
    fn a_check_that_reads_the_generated_host_brings_the_host_build_along() {
        for check in NEEDS_GENERATED_HOST {
            let mut selection = Selection::nothing();
            selection.add(&[check], false);
            selection.add_generated_host_when_needed();
            assert!(selection.includes(HOST_BUILD), "{check}");
        }
    }

    #[test]
    fn every_check_is_selected_by_some_rule() {
        for (name, _) in &CHECKS {
            let reachable = EVERY_CHANGE.contains(name)
                || RULES
                    .iter()
                    .any(|rule| matches!(rule.effect, Effect::Only { checks, .. } if checks.contains(name)));
            assert!(reachable, "{name} is never selected by a path rule");
        }
    }

    #[test]
    fn the_rules_name_only_checks_that_exist() {
        let known = every_check();
        for rule in RULES {
            if let Effect::Only { checks, .. } = rule.effect {
                assert!(checks.iter().all(|check| known.contains(check)), "{checks:?}");
            }
        }
    }
}

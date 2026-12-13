use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const PACKAGE_FLAG: &str = "--package";
const WORKSPACE_FLAG: &str = "--workspace";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Everything,
    Packages(BTreeSet<String>),
}

impl Scope {
    #[must_use]
    pub fn nothing() -> Self {
        Self::Packages(BTreeSet::new())
    }

    pub fn include(&mut self, other: Self) {
        match (&mut *self, other) {
            (Self::Packages(own), Self::Packages(more)) => own.extend(more),
            (_, Self::Everything) => *self = Self::Everything,
            (Self::Everything, Self::Packages(_)) => {}
        }
    }

    #[must_use]
    pub fn covers(&self, package: &str) -> bool {
        match self {
            Self::Everything => true,
            Self::Packages(packages) => packages.contains(package),
        }
    }

    #[must_use]
    pub fn cargo_arguments(&self) -> Vec<String> {
        match self {
            Self::Everything => vec![WORKSPACE_FLAG.to_owned()],
            Self::Packages(packages) => {
                packages.iter().flat_map(|package| [PACKAGE_FLAG.to_owned(), package.clone()]).collect()
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct PackageGraph {
    directories: Vec<(String, PathBuf)>,
    dependents: BTreeMap<String, BTreeSet<String>>,
}

impl PackageGraph {
    #[must_use]
    pub fn new(
        root: &Path,
        directories: &BTreeMap<String, PathBuf>,
        dependencies: &BTreeMap<String, BTreeSet<String>>,
    ) -> Self {
        let directories = directories
            .iter()
            .map(|(name, directory)| {
                (name.clone(), directory.strip_prefix(root).unwrap_or(directory).to_path_buf())
            })
            .collect();
        let mut dependents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (package, wanted) in dependencies {
            for dependency in wanted.iter().filter(|dependency| *dependency != package) {
                dependents.entry(dependency.clone()).or_default().insert(package.clone());
            }
        }
        Self { directories, dependents }
    }

    fn owner(&self, file: &str) -> Option<&str> {
        self.directories
            .iter()
            .filter(|(_, directory)| Path::new(file).starts_with(directory))
            .max_by_key(|(_, directory)| directory.components().count())
            .map(|(name, _)| name.as_str())
    }

    fn with_dependents(&self, package: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::from([package.to_owned()]);
        let mut pending = vec![package];
        while let Some(current) = pending.pop() {
            for dependent in self.dependents.get(current).into_iter().flatten() {
                if found.insert(dependent.clone()) {
                    pending.push(dependent);
                }
            }
        }
        found
    }

    #[must_use]
    pub fn affected_by(&self, file: &str) -> Scope {
        self.owner(file).map_or(Scope::Everything, |package| Scope::Packages(self.with_dependents(package)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "/work";

    fn graph() -> PackageGraph {
        let directories: BTreeMap<String, PathBuf> = [
            ("base", "/work/crates/base"),
            ("middle", "/work/crates/middle"),
            ("leaf", "/work/crates/leaf"),
            ("alone", "/work/crates/alone"),
            ("nested", "/work/crates/base/nested"),
        ]
        .into_iter()
        .map(|(name, directory)| (name.to_owned(), PathBuf::from(directory)))
        .collect();
        let edges = [("middle", "base"), ("leaf", "middle"), ("leaf", "base"), ("base", "base")];
        let mut dependencies: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (package, dependency) in edges {
            dependencies.entry(package.to_owned()).or_default().insert(dependency.to_owned());
        }
        PackageGraph::new(Path::new(ROOT), &directories, &dependencies)
    }

    fn packages(names: &[&str]) -> Scope {
        Scope::Packages(names.iter().map(|name| (*name).to_owned()).collect())
    }

    #[test]
    fn a_scope_covers_the_packages_it_names_and_every_package_when_it_is_everything() {
        assert!(Scope::Everything.covers("alone"));
        assert!(packages(&["leaf"]).covers("leaf"));
        assert!(!packages(&["leaf"]).covers("base"));
        assert!(!Scope::nothing().covers("leaf"));
    }

    #[test]
    fn a_leaf_package_runs_only_itself() {
        assert_eq!(graph().affected_by("crates/leaf/src/lib.rs"), packages(&["leaf"]));
        assert_eq!(graph().affected_by("crates/alone/tests/it.rs"), packages(&["alone"]));
    }

    #[test]
    fn a_package_many_depend_on_runs_all_of_them_directly_or_through_another() {
        assert_eq!(graph().affected_by("crates/base/src/lib.rs"), packages(&["base", "middle", "leaf"]));
        assert_eq!(graph().affected_by("crates/middle/src/lib.rs"), packages(&["middle", "leaf"]));
    }

    #[test]
    fn a_package_inside_another_directory_owns_its_own_files() {
        assert_eq!(graph().affected_by("crates/base/nested/src/lib.rs"), packages(&["nested"]));
        assert!(
            !graph().affected_by("crates/base/src/lib.rs").cargo_arguments().contains(&"nested".to_owned())
        );
    }

    #[test]
    fn a_file_no_package_owns_runs_everything() {
        assert_eq!(graph().affected_by("proofs/stray.rs"), Scope::Everything);
        assert_eq!(graph().affected_by("crates/baseline/src/lib.rs"), Scope::Everything);
    }

    #[test]
    fn including_a_scope_keeps_everything_once_it_is_everything() {
        let mut scope = Scope::nothing();
        scope.include(packages(&["leaf"]));
        scope.include(packages(&["alone"]));
        assert_eq!(scope, packages(&["alone", "leaf"]));
        scope.include(Scope::Everything);
        scope.include(packages(&["leaf"]));
        assert_eq!(scope, Scope::Everything);
    }

    #[test]
    fn names_the_cargo_arguments_of_a_scope() {
        assert_eq!(Scope::Everything.cargo_arguments(), ["--workspace"]);
        assert_eq!(packages(&["a", "b"]).cargo_arguments(), ["--package", "a", "--package", "b"]);
        assert_eq!(Scope::nothing().cargo_arguments(), Vec::<String>::new());
    }
}

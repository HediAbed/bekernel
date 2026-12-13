use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use build_record::{MANIFEST_FILE, sha256_hex_of_stream};

use crate::workspace::{SERVER_BINARY, Workspace};
use crate::{XtaskError, files, layer_manifest, process, site};

const PRODUCT: &str = "bekernel";
const PLATFORM: &str = "linux-x86_64";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const SITE_DIRECTORY: &str = "site";
const LAYERS_DIRECTORY: &str = "layers";
const LICENSE_FILE: &str = "LICENSE";
const ARCHIVE_SUFFIX: &str = "tar";
const CHECKSUM_SUFFIX: &str = "sha256";
const ARCHIVE_DEADLINE: Duration = Duration::from_mins(10);
const SAME_BYTES_ON_EVERY_BUILD: [&str; 6] =
    ["--sort=name", "--mtime=@0", "--owner=0", "--group=0", "--numeric-owner", "--mode=go-w"];
const BYTES_PER_MEBIBYTE: u64 = 1024 * 1024;

fn archive_name() -> String {
    format!("{PRODUCT}-{VERSION}-{PLATFORM}")
}

fn copy_layers(source: &Path, target: &Path) -> Result<(), XtaskError> {
    let manifest = layer_manifest::read(source)?;
    let listed = manifest.layers.iter().map(|layer| layer.file.as_str());
    for file in listed.chain([MANIFEST_FILE]) {
        files::require_regular_file(&source.join(file))?;
        files::copy_file(&source.join(file), &target.join(file))?;
    }
    Ok(())
}

fn stage(workspace: &Workspace, staged: &Path) -> Result<(), XtaskError> {
    let site = site::generate(workspace)?;
    let server = process::build_static_server(workspace)?;
    files::recreate_directory(staged)?;
    files::copy_file(&server, &staged.join(SERVER_BINARY))?;
    files::copy_directory(&site, &staged.join(SITE_DIRECTORY))?;
    copy_layers(&workspace.layers_directory(), &staged.join(LAYERS_DIRECTORY))?;
    files::copy_file(&workspace.root.join(LICENSE_FILE), &staged.join(LICENSE_FILE))
}

fn pack(directory: &Path, name: &str, archive_file: &str) -> Result<PathBuf, XtaskError> {
    let arguments: Vec<&str> = ["--create", "--file", archive_file]
        .into_iter()
        .chain(SAME_BYTES_ON_EVERY_BUILD)
        .chain([name])
        .collect();
    process::tool(directory, process::TAR, &arguments, ARCHIVE_DEADLINE)?;
    Ok(directory.join(archive_file))
}

fn checksum_line(sha256: &str, archive_file: &str) -> String {
    format!("{sha256}  {archive_file}\n")
}

fn write_checksum(archive: &Path, archive_file: &str) -> Result<String, XtaskError> {
    let sha256 = File::open(archive).and_then(sha256_hex_of_stream).map_err(XtaskError::io(archive))?;
    let checksum = archive.with_file_name(format!("{archive_file}.{CHECKSUM_SUFFIX}"));
    fs::write(&checksum, checksum_line(&sha256, archive_file)).map_err(XtaskError::io(&checksum))?;
    Ok(sha256)
}

pub fn build(workspace: &Workspace, out: &mut impl Write) -> Result<(), XtaskError> {
    let directory = workspace.archive_directory();
    let name = archive_name();
    let archive_file = format!("{name}.{ARCHIVE_SUFFIX}");
    let staged = directory.join(&name);
    stage(workspace, &staged)?;
    let archive = pack(&directory, &name, &archive_file)?;
    fs::remove_dir_all(&staged).map_err(XtaskError::io(&staged))?;
    let sha256 = write_checksum(&archive, &archive_file)?;
    let size = fs::metadata(&archive).map_err(XtaskError::io(&archive))?.len();
    writeln!(out, "{} ({} MiB)", archive.display(), size / BYTES_PER_MEBIBYTE)?;
    writeln!(out, "SHA-256 {sha256}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use build_record::LayerEntry;

    use super::*;

    fn layer(file: &str) -> LayerEntry {
        LayerEntry {
            name: "base".to_owned(),
            id: "id".to_owned(),
            file: file.to_owned(),
            size: 5,
            sha256: "00".to_owned(),
        }
    }

    #[test]
    fn copies_the_manifest_and_only_the_layers_it_names() {
        let root = tempfile::tempdir().unwrap();
        let (source, target) = (root.path().join("layers"), root.path().join("staged"));
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("current.erofs"), "layer").unwrap();
        fs::write(source.join("left-over.erofs"), "old").unwrap();
        layer_manifest::write(&source, vec![layer("current.erofs")]).unwrap();
        copy_layers(&source, &target).unwrap();
        assert_eq!(fs::read_to_string(target.join("current.erofs")).unwrap(), "layer");
        assert!(target.join(MANIFEST_FILE).is_file());
        assert!(!target.join("left-over.erofs").exists());
    }

    #[test]
    fn refuses_a_layer_that_is_a_link() {
        let root = tempfile::tempdir().unwrap();
        let (source, target) = (root.path().join("layers"), root.path().join("staged"));
        fs::create_dir_all(&source).unwrap();
        fs::write(root.path().join("private"), "secret").unwrap();
        std::os::unix::fs::symlink(root.path().join("private"), source.join("current.erofs")).unwrap();
        layer_manifest::write(&source, vec![layer("current.erofs")]).unwrap();
        assert!(matches!(copy_layers(&source, &target), Err(XtaskError::NotRegularFile(_))));
    }

    #[test]
    fn the_checksum_line_is_one_the_sha256sum_tool_checks() {
        assert_eq!(checksum_line("ab12", "bekernel.tar"), "ab12  bekernel.tar\n");
    }
}

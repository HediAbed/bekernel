use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::desktop_pins::ErofsBuilder;
use crate::erofs_tools::{self, ToolCommand};
use crate::{XtaskError, files, process};

const LIBRARY_PATH_FLAG: &str = "--library-path";
const MKFS_PROGRAM: &str = "mkfs.erofs";
const FSCK_PROGRAM: &str = "fsck.erofs";
const TEMPORARY_SUFFIX: &str = ".tmp";
const TAR_INPUT_FLAG: &str = "--tar=f";
const MKFS_TIME_FLAG: &str = "--mkfs-time";
const PACK_DEADLINE: Duration = Duration::from_mins(30);

fn pack_options(uuid: &str, builder: &ErofsBuilder) -> Vec<String> {
    vec![
        TAR_INPUT_FLAG.to_owned(),
        format!("-L{}", builder.label),
        format!("-U{uuid}"),
        format!("-z{}", builder.compression),
        format!("-C{}", builder.cluster_bytes),
        format!("-T{}", builder.build_time_seconds),
        MKFS_TIME_FLAG.to_owned(),
    ]
}

fn run_tool(command: &ToolCommand, tool_arguments: &[String], directory: &Path) -> Result<(), XtaskError> {
    let loader = command.loader.to_string_lossy();
    let library = command.library.to_string_lossy();
    let program = command.program.to_string_lossy();
    let mut arguments = vec![LIBRARY_PATH_FLAG, &library, &program];
    arguments.extend(tool_arguments.iter().map(String::as_str));
    process::tool(directory, &loader, &arguments, PACK_DEADLINE).map(drop)
}

pub fn pack(
    erofs_tools_root: &Path,
    builder: &ErofsBuilder,
    directory: &Path,
    archive: &str,
    image: &str,
    uuid: &str,
) -> Result<(), XtaskError> {
    files::require_regular_file(&directory.join(archive))?;
    let temporary = format!("{image}{TEMPORARY_SUFFIX}");
    let mut mkfs_arguments = pack_options(uuid, builder);
    mkfs_arguments.extend([temporary.clone(), archive.to_owned()]);
    run_tool(&erofs_tools::command(erofs_tools_root, MKFS_PROGRAM), &mkfs_arguments, directory)?;
    run_tool(
        &erofs_tools::command(erofs_tools_root, FSCK_PROGRAM),
        std::slice::from_ref(&temporary),
        directory,
    )?;
    let packed = directory.join(&temporary);
    fs::rename(&packed, directory.join(image)).map_err(XtaskError::io(&packed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_pins::desktop_pins;

    #[test]
    fn packs_with_the_pinned_options_and_the_uuid_of_the_layer() {
        assert_eq!(
            pack_options("01234567-89ab-cdef-0123-456789abcdef", &desktop_pins().erofs_builder),
            [
                "--tar=f",
                "-Lkwroot",
                "-U01234567-89ab-cdef-0123-456789abcdef",
                "-zzstd,level=15",
                "-C131072",
                "-T1767225600",
                "--mkfs-time",
            ]
        );
    }
}

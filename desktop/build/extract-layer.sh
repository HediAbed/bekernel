#!/bin/sh
set -eu

loader="$1"
library="$2"
program="$3"
image="$4"
work="$5"
tree="$work/tree"
unfaked_diagnostics='cannot be preloaded|failed to change ownership|ignored xattr'
unfaked_status=3

"$loader" --library-path "$library:$LD_LIBRARY_PATH" "$program" --extract="$tree" --xattrs --preserve "$image" 2>"$work/diagnostics"
if grep -E "$unfaked_diagnostics" "$work/diagnostics"; then exit "$unfaked_status"; fi
cd "$tree"
find . -printf '%y\0%m\0%U\0%G\0%s\0%l\0%i\0%n\0%p\0' >"$work/entries"
find . -type f -exec sha256sum -z {} + >"$work/hashes"
find . -exec stat --printf '%F %t:%T %n\0' {} + >"$work/devices"
getfattr -R -h -d -m '^trusted.overlay.opaque$' . >"$work/opaque"
chmod -R u+rwX "$tree"
rm -rf "$tree"

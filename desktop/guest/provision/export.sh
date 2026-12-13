#!/bin/sh
set -eu

usage_exit=2
[ "$#" -eq 2 ] || { echo "usage: $0 LAYER_NAME ARCHIVE" >&2; exit "$usage_exit"; }

layer_name=$1
archive=$2
marker_directory=/usr/lib/kw-layers
state_dir=$(sed -n 's/^state=//p' /run/kw-base)

[ -d "$state_dir/upper" ] || { echo "export: no data disk upper layer in /run/kw-base" >&2; exit 1; }

install -d "$marker_directory"
: >"$marker_directory/$layer_name"
sync
tar --create --file="$archive" --directory="$state_dir/upper" --exclude=./mnt/desktop-build --numeric-owner --xattrs --xattrs-include='*' \
	--xattrs-exclude='trusted.overlay.impure' --xattrs-exclude='trusted.overlay.origin' --pax-option=delete=atime,delete=ctime --sort=name .

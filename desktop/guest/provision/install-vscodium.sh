#!/bin/sh
set -eu

. "$(dirname "$0")/layer-common.sh"

usage_exit=2

[ "$#" -eq 3 ] || { echo "usage: $0 DEBIAN_SNAPSHOT SECURITY_SNAPSHOT VSCODIUM_DEB" >&2; exit "$usage_exit"; }

install_with_apt "$1" "$2" "$3"
restore_apt_sources "$1" "$2"
remove_build_state

#!/bin/sh
set -eu

. "$(dirname "$0")/layer-common.sh"

usage_exit=2
chromium_package=chromium

[ "$#" -eq 2 ] || { echo "usage: $0 DEBIAN_SNAPSHOT SECURITY_SNAPSHOT" >&2; exit "$usage_exit"; }

install_with_apt "$1" "$2" "$chromium_package"
restore_apt_sources "$1" "$2"
remove_build_state

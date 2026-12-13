#!/bin/sh
set -eu

. "$(dirname "$0")/layer-common.sh"

usage_exit=2
min_args=3
host_name=bekernel
chromium_package=chromium
packages_file=$(dirname "$0")/../packages
base_image_files="/etc/profile.d/kw-apt.sh /etc/profile.d/kw-prompt.sh /usr/local/sbin/kw-apt-install /usr/lib/kw-commands /usr/bin/glimmer /usr/lib/kw/wlandr /usr/lib/kw/xwayland-satellite /usr/local/bin/docker /usr/local/libexec/kw-docker-runtime"
base_image_packages=libxcb-cursor0
panel_defaults=/etc/xdg/xfce4/panel/default.xml
pager_plugin_id_pattern='name="plugin-\([0-9][0-9]*\)" type="string" value="pager"'

[ "$#" -ge "$min_args" ] || { echo "usage: $0 DEBIAN_SNAPSHOT SECURITY_SNAPSHOT LOCAL_DEB..." >&2; exit "$usage_exit"; }

debian_snapshot=$1
security_snapshot=$2
shift 2

remove_workspace_pager() {
	pager_id=$(sed -n "s/.*$pager_plugin_id_pattern.*/\1/p" "$panel_defaults")
	[ -n "$pager_id" ] || { echo "$panel_defaults has no workspace pager to remove" >&2; exit 1; }
	sed -i -e "/name=\"plugin-$pager_id\" type=\"string\" value=\"pager\"/d" -e "/<value type=\"int\" value=\"$pager_id\"\/>/d" "$panel_defaults"
}

remove_base_image_leftovers() {
	rm -rf $base_image_files
	apt-get purge --yes $base_image_packages
}

set_host_name() {
	printf '%s\n' "$host_name" >/etc/hostname
	printf '127.0.0.1\tlocalhost\n127.0.1.1\t%s\n::1\tlocalhost ip6-localhost ip6-loopback\n' "$host_name" >/etc/hosts
	hostname "$host_name"
}

pin_apt_to_snapshot "$debian_snapshot" "$security_snapshot"
apt-get update
grep -vx "$chromium_package" "$packages_file" | xargs apt-get install --yes --no-install-recommends
apt-get install --yes --no-install-recommends "$@"
restore_apt_sources "$debian_snapshot" "$security_snapshot"
remove_workspace_pager
remove_base_image_leftovers
set_host_name
remove_build_state

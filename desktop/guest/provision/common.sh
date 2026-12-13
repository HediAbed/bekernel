guest_root=$(dirname "$(dirname "$(readlink -f "$0")")")
. "$guest_root/system/etc/default/desktop"

home=$(getent passwd "$session_user" | cut -d: -f6)
base_image_name=unkernel
name_scan_roots="/etc /usr/local /usr/lib/lsb /usr/sbin /usr/share/glib-2.0 /home /root"

export DEBIAN_FRONTEND=noninteractive

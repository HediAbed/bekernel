#!/bin/sh
set -eu

. "$(dirname "$0")/common.sh"
. "$(dirname "$0")/layer-common.sh"

usage_exit=2
[ "$#" -eq 1 ] || { echo "usage: $0 DISTRO_NAME" >&2; exit "$usage_exit"; }
distro_name=$1

product_name=bekernel
schema_dir=/usr/share/glib-2.0/schemas
system_applications=/usr/share/applications
user_applications=$home/.local/share/applications
open_command=/usr/local/libexec/desktop/open-in-running-app
chromium_command=/usr/local/libexec/desktop/start-chromium
codium_command=/usr/share/codium/codium
terminal_command=xfce4-terminal
file_manager_command=thunar
base_image_readme=$home/README

remove_base_image_readme() {
	rm -f "$base_image_readme"
}

install_system_files() {
	cp --recursive --no-preserve=ownership "$guest_root/system/." /
	ln --symbolic --force ../proc/self/mounts /etc/mtab
	update-rc.d desktop defaults
	/usr/lib/*/glib-2.0/glib-compile-schemas "$schema_dir"
}

focus_running_app_instead_of_starting_another() {
	awk -v open="$open_command" -v app_id="$1" -v command="$2" '
		/^\[/ { main = ($0 == "[Desktop Entry]") }
		main && /^Exec=/ {
			targets = ""
			count = split(substr($0, length("Exec=") + 1), words, " ")
			for (word = 1; word <= count; word++) {
				if (words[word] ~ /^%[fFuU]$/) targets = targets " " words[word]
			}
			$0 = "Exec=" open " " app_id " " command " --" targets
		}
		{ print }
	' "$system_applications/$1.desktop" >"$user_applications/$1.desktop"
}

start_command_instead_of_helper() {
	awk -v command="$2" '
		/^\[/ { main = ($0 == "[Desktop Entry]") }
		main && /^Exec=/ { $0 = "Exec=" command }
		{ print }
	' "$system_applications/$1.desktop" >"$user_applications/$1.desktop"
}

install_user_files() {
	usermod --append --groups "$session_groups" "$session_user"
	cp --recursive --no-preserve=ownership "$guest_root/home/." "$home/"
	mkdir -p "$user_applications"
	focus_running_app_instead_of_starting_another chromium "$chromium_command"
	focus_running_app_instead_of_starting_another com.visualstudio.CodeOSS "$codium_command"
	start_command_instead_of_helper xfce4-terminal-emulator "$terminal_command"
	start_command_instead_of_helper xfce4-file-manager "$file_manager_command %u"
	start_command_instead_of_helper xfce4-web-browser "$chromium_command %u"
	chown --recursive "$session_user:$session_user" "$home"
}

rename_base_image_name() {
	grep -rIl "$base_image_name" $name_scan_roots | xargs --no-run-if-empty sed -i "s/$base_image_name/$product_name/g"
}

verify_base_image_name_gone() {
	remaining=$( { grep -rIil "$base_image_name" $name_scan_roots || true; find $name_scan_roots -iname "*$base_image_name*"; })
	[ -z "$remaining" ] || { echo "install-desktop: $base_image_name is still in: $remaining" >&2; exit 1; }
}

label_distro() {
	printf '%s\n' "$distro_name" >/usr/lib/kw-distro
}

remove_base_image_readme
install_system_files
install_user_files
rename_base_image_name
verify_base_image_name_gone
label_distro
remove_build_state

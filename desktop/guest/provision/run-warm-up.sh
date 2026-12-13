#!/bin/sh
set -eu

. "$(dirname "$0")/common.sh"
. "$(dirname "$0")/layer-common.sh"

warm_up=$(dirname "$0")/warm-up.sh

remove_run_state() {
	rm -f "$home"/.config/VSCodium/Singleton* "$home"/.config/VSCodium/DIPS* "$home"/.config/VSCodium/Trust\ Tokens* \
		"$home"/.config/VSCodium/Network\ Persistent\ State "$home"/.xsession-errors* "$home/.local/share/recently-used.xbel"
	rm -rf "$home/.config/VSCodium/machineid" "$home/.config/VSCodium/Cookies" "$home/.config/VSCodium/Cookies-journal" \
		"$home/.config/VSCodium/User/globalStorage/storage.json" "$home/.vscode-oss-shared" \
		"$home/.config/VSCodium/Backups" "$home/.config/VSCodium/Crashpad" "$home/.config/VSCodium/Local Storage" \
		"$home/.config/VSCodium/Session Storage" "$home/.config/VSCodium/blob_storage" "$home/.config/VSCodium/logs" \
		"$home/.config/VSCodium/User/workspaceStorage" \
		"$home/.local/state/VSCodium" "$home/.local/share/pki" "$home/.config/chromium" "$home/.cache/chromium" "$home/.config/pulse"
}

"$warm_up"
remove_run_state
remove_build_state

#!/bin/sh
set -eu

. /usr/local/libexec/desktop/settings.sh

desktop_service=/etc/init.d/desktop
applications_dir=/usr/share/applications
warm_apps="chromium com.visualstudio.CodeOSS"
welcome_title=Welcome.txt
window_polls=2400
idle_sample_s=5
idle_samples_needed=3
idle_samples_max=120
idle_busy_ticks=50
timeout_exit=124

in_session() {
	"$libexec/run-as-user" env WAYLAND_DISPLAY="$wayland_display" "$@"
}

in_session_bus() {
	in_session sh -c 'export "$(tr "\0" "\n" </proc/"$(pgrep -xo xfce4-session)"/environ | grep ^DBUS_SESSION_BUS_ADDRESS=)"; exec "$@"' sh "$@"
}

busy_ticks() {
	awk '$1 == "cpu" { print $2 + $3 + $4 + $7 + $8 + $9 }' /proc/stat
}

wait_idle() {
	quiet=0
	samples=0
	before=$(busy_ticks)
	while [ "$quiet" -lt "$idle_samples_needed" ]; do
		[ "$samples" -lt "$idle_samples_max" ] || { echo "warm-up: $1 still busy" >&2; exit "$timeout_exit"; }
		sleep "$idle_sample_s"
		now=$(busy_ticks)
		if [ $((now - before)) -lt "$idle_busy_ticks" ]; then quiet=$((quiet + 1)); else quiet=0; fi
		before=$now
		samples=$((samples + 1))
	done
}

window_shown() {
	in_session wlrctl toplevel find app_id:"$1" 2>/dev/null
}

welcome_shown() {
	in_session wlrctl toplevel list 2>/dev/null | grep -qF "$welcome_title"
}

wait_until() {
	poll=0
	until "$@"; do
		[ "$poll" -lt "$window_polls" ] || { echo "warm-up: timed out waiting for $*" >&2; exit "$timeout_exit"; }
		sleep "$poll_interval_s"
		poll=$((poll + 1))
	done
}

window_closed() {
	! window_shown "$1"
}

"$desktop_service" start
echo "warm-up: waiting for the welcome file"
wait_until welcome_shown
for app_id in $warm_apps; do
	in_session_bus gio launch "$applications_dir/$app_id.desktop"
done
for app_id in $warm_apps; do
	echo "warm-up: waiting for $app_id"
	wait_until window_shown "$app_id"
done
wait_idle "the first start"
for app_id in $warm_apps; do
	in_session wlrctl toplevel close app_id:"$app_id"
	wait_until window_closed "$app_id"
done
wait_idle "the shutdown of the apps"
"$desktop_service" stop

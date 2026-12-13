if [ -z "${WAYLAND_DISPLAY:-}" ]; then
	for _kw_d in /run/user/*; do
		[ -d "$_kw_d" ] && [ -O "$_kw_d" ] && [ -S "$_kw_d/wayland-0" ] || continue
		export XDG_RUNTIME_DIR="$_kw_d" WAYLAND_DISPLAY=wayland-0
	done
	unset _kw_d
fi
if [ -n "${WAYLAND_DISPLAY:-}" ]; then
	export XDG_SESSION_TYPE="${XDG_SESSION_TYPE:-wayland}"
	export GDK_BACKEND="${GDK_BACKEND:-wayland,x11}"
	export QT_QPA_PLATFORM="${QT_QPA_PLATFORM:-wayland;xcb}"
	export SDL_VIDEODRIVER="${SDL_VIDEODRIVER:-wayland,x11}"
	export SDL_VIDEO_WAYLAND_PREFER_LIBDECOR="${SDL_VIDEO_WAYLAND_PREFER_LIBDECOR:-1}"
	export MOZ_ENABLE_WAYLAND="${MOZ_ENABLE_WAYLAND:-1}"
	export ELECTRON_OZONE_PLATFORM_HINT="${ELECTRON_OZONE_PLATFORM_HINT:-auto}"
	if [ -z "${DISPLAY:-}" ] && [ -x /usr/bin/Xwayland ]; then
		case $WAYLAND_DISPLAY in /*) _kw_x=$WAYLAND_DISPLAY.x11 ;; *) _kw_x=${XDG_RUNTIME_DIR:-}/$WAYLAND_DISPLAY.x11 ;; esac
		if [ -r "$_kw_x" ] && read -r _kw_x < "$_kw_x"; then
			case $_kw_x in :[0-9]*) [ -S "/tmp/.X11-unix/X${_kw_x#:}" ] && export DISPLAY="$_kw_x" ;; esac
		fi
		unset _kw_x
	fi
fi

#!/usr/bin/env bash
set -euo pipefail

root=/repo
work=/work
vendor="$work/vendor"
toolchain="$vendor/toolchain/bin"
linux_source="$vendor/src/linux"
libs="$work/libs"
output="$work/output"
jobs="${JOBS:-$(nproc)}"

: "${LINUX_REPO:?the repository of the kernel sources}"
: "${LINUX_COMMIT:?the commit of the kernel sources}"
PATCH_DIRECTORY="$root/kernel/patches/linux"

STAMP_ID_LENGTH=12

prepare_linux_source() {
	"$root/kernel/build/linux-tree.sh" "$linux_source" "$LINUX_REPO" "$LINUX_COMMIT" "$PATCH_DIRECTORY"
}

build_stamps() {
	local library="$1" id when
	id="$(
		{
			echo "tree $(git -C "$linux_source" rev-parse 'HEAD^{tree}')"
			(cd "$root" && find kernel/linker kernel/build/fake-llvm \( -type f -o -type l \) -print0 | sort -z | xargs -0 sha256sum)
			sha256sum "$libs/libkwemu-up.a" "$libs/libkwemu-smp.a" | cut -d' ' -f1
		} | sha256sum | cut -c"1-$STAMP_ID_LENGTH"
	)"
	when="$(git -C "$linux_source" log -1 --format=%at HEAD)"
	export KBUILD_BUILD_USER=bekernel
	export KBUILD_BUILD_HOST=bekernel
	export KBUILD_BUILD_VERSION="$id"
	KBUILD_BUILD_TIMESTAMP="$(LC_ALL=C date -u -d "@$when")"
	export KBUILD_BUILD_TIMESTAMP
	echo "kernel stamps: #$KBUILD_BUILD_VERSION $KBUILD_BUILD_TIMESTAMP ($library)"
}

check_config() {
	local out="$1" bad
	shift
	bad="$(cd "$linux_source/arch/wasm/configs" && awk -v cfg="$out/.config" '
		function key(l) {
			if (l ~ /^CONFIG_[A-Za-z0-9_]+=/) { sub(/=.*/, "", l); return l }
			if (l ~ /^# CONFIG_[A-Za-z0-9_]+ is not set$/) { l = substr(l, 3); sub(/ is not set$/, "", l); return l }
			return ""
		}
		{ k = key($0) }
		k == "" { next }
		FILENAME != cfg { want[k] = $0; next }
		{ have[k] = $0 }
		END {
			for (k in want) {
				w = want[k]; h = (k in have) ? have[k] : "# " k " is not set"
				if (w ~ /^#/ ? h !~ /^#/ : w != h) print "  " w " (.config: " h ")"
			}
		}' "$@" "$out/.config")"
	if [ -n "$bad" ]; then
		echo "$out/.config lacks what $* set (dependencies not met?):" >&2
		echo "$bad" >&2
		return 1
	fi
}

lower_kernel() {
	local out="$1" wasm_opt="$vendor/toolchain/binaryen/bin/wasm-opt"
	"$wasm_opt" "$out/vmlinux" -g --memory64-lowering --table64-lowering -O2 -o "$out/vmlinux32.wasm.tmp"
	mv "$out/vmlinux32.wasm.tmp" "$out/vmlinux32.wasm"
}

build_kernel() {
	local variant="$1" out="$output/$1" fragments=(kw_defconfig)
	local library="$libs/libkwemu-$variant.a"
	[ "$variant" != smp ] || fragments+=(kw_smp.config)
	prepare_linux_source
	build_stamps "$variant"
	local make_command=(make -C "$linux_source" O="$out" ARCH=wasm
		LLVM="$root/kernel/build/fake-llvm/" REAL_LLVM="$toolchain/"
		CROSS_COMPILE=wasm64-unknown-unknown- HOSTCC=gcc KWEMU="$library")
	mkdir -p "$out"
	"${make_command[@]}" "${fragments[@]}"
	check_config "$out" "${fragments[@]}"
	"${make_command[@]}" -j"$jobs" vmlinux
	lower_kernel "$out"
}

case "${1:-}" in
up) build_kernel up ;;
smp) build_kernel smp ;;
*)
	echo "usage: $0 up|smp" >&2
	exit 2
	;;
esac

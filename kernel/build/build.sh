#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"

: "${RUST_KERNEL_PACKAGE:?the cargo package of the kernel emulator library, given by cargo xtask kernel}"
LINUX_REPOSITORY="$(cat "$repo/kernel/linux/repository")"
LINUX_COMMIT="$(cat "$repo/kernel/linux/commit")"
: "${BEKERNEL_TOOLCHAIN:?the directory of the shared toolchain, given by cargo xtask kernel}"
WORK_DIR="${WORK_DIR:-$repo/target/kernel-build}"
TOOLCHAIN_DIR="$BEKERNEL_TOOLCHAIN"
LINUX_SOURCE_DIR="$WORK_DIR/linux-source"
TOOLCHAIN_DONE_FILE=complete
CONTAINER_WORK=/work
CONTAINER_REPO=/repo
CONTAINER_VENDOR=$CONTAINER_WORK/vendor
CONTAINER_LINUX_SOURCE=$CONTAINER_VENDOR/src/linux
CONTAINER_CPUS=16
JOBS=16
IMAGE_TAG_HASH_LENGTH=12
IMAGE_TAG="bekernel-kernel-build:$(sha256sum "$here/Dockerfile" | cut -c"1-$IMAGE_TAG_HASH_LENGTH")"
COMMITTER_DATE="@0 +0000"
FAILURE_TAIL_LINES=60
QUIET_STEPS=" image clean initramfs libs toolchain up smp "
ALL_STEPS="image clean initramfs toolchain libs up smp"
INITRAMFS_BUILT=initramfs.cpio
INITRAMFS_COMMITTED="$repo/kernel/parts/initramfs.cpio"
log_dir="$WORK_DIR/logs"

container_on() {
	local vendor_dir="$1" vendor_mode="$2"
	shift 2
	mkdir -p "$WORK_DIR/home" "$LINUX_SOURCE_DIR"
	docker run --rm --init ${DOCKER_FLAGS:-} \
		--cpus="$CONTAINER_CPUS" \
		--user "$(id -u):$(id -g)" \
		-e HOME="$CONTAINER_WORK/home" \
		-e GIT_CONFIG_GLOBAL="$CONTAINER_WORK/home/gitconfig" \
		-e GIT_COMMITTER_DATE="$COMMITTER_DATE" \
		-e JOBS="$JOBS" -e LINUX_REPO="$LINUX_REPOSITORY" -e LINUX_COMMIT="$LINUX_COMMIT" \
		-v "$WORK_DIR:$CONTAINER_WORK" \
		-v "$vendor_dir:$CONTAINER_VENDOR:$vendor_mode" \
		-v "$LINUX_SOURCE_DIR:$CONTAINER_LINUX_SOURCE" \
		-v "$repo:$CONTAINER_REPO:ro" \
		-w "$CONTAINER_WORK" \
		"$IMAGE_TAG" "$@"
}

container() {
	container_on "$TOOLCHAIN_DIR" ro "$@"
}

timed() {
	local name="$1" started status seconds log="$log_dir/$1.log"
	shift
	mkdir -p "$log_dir"
	started="$(date +%s.%N)"
	set +e
	if [[ "$QUIET_STEPS" == *" $name "* ]]; then
		(
			set -e
			"$@"
		) >"$log" 2>&1
		status=$?
		[ "$status" -eq 0 ] || tail -n "$FAILURE_TAIL_LINES" "$log" >&2
	else
		(
			set -e
			"$@"
		) 2>&1 | tee "$log"
		status="${PIPESTATUS[0]}"
	fi
	set -e
	seconds="$(awk -v a="$started" -v b="$(date +%s.%N)" 'BEGIN { printf "%.1f", b - a }')"
	printf '%s\t%s\t%s\n' "$name" "$seconds" "$(date -Is)" >>"$log_dir/timings.tsv"
	echo "step $name: exit $status in $seconds s (log $log)"
	return "$status"
}

step_image() {
	docker build -t "$IMAGE_TAG" -f "$here/Dockerfile" "$here"
}

step_clean() {
	rm -rf "$WORK_DIR/output" "$WORK_DIR/libs" "$WORK_DIR/cargo-target"
}

step_initramfs() {
	mkdir -p "$WORK_DIR"
	"$repo/kernel/initramfs/build.sh" "$WORK_DIR/$INITRAMFS_BUILT"
	cmp -s "$WORK_DIR/$INITRAMFS_BUILT" "$INITRAMFS_COMMITTED" || {
		echo "$INITRAMFS_COMMITTED is not what kernel/initramfs builds: run kernel/initramfs/build.sh $INITRAMFS_COMMITTED" >&2
		return 1
	}
}

step_toolchain() {
	[ ! -f "$TOOLCHAIN_DIR/$TOOLCHAIN_DONE_FILE" ] || return 0
	local partial="$TOOLCHAIN_DIR.$$.partial"
	rm -rf "$partial"
	mkdir -p "$partial/src/linux"
	container_on "$partial" rw "$CONTAINER_REPO/kernel/build/toolchain.sh"
	touch "$partial/$TOOLCHAIN_DONE_FILE"
	if ! mv -T "$partial" "$TOOLCHAIN_DIR" 2>/dev/null; then
		rm -rf "$partial"
		[ -f "$TOOLCHAIN_DIR/$TOOLCHAIN_DONE_FILE" ]
	fi
}
step_libs() {
	container "$CONTAINER_REPO/kernel/build/libs.sh" \
		"$CONTAINER_WORK/libs" "$CONTAINER_WORK/cargo-target" "$RUST_KERNEL_PACKAGE" "${KERNEL_FEATURES:-}"
}
step_up() { container "$CONTAINER_REPO/kernel/build/linux.sh" up; }
step_smp() { container "$CONTAINER_REPO/kernel/build/linux.sh" smp; }

usage() {
	echo "usage: driven by cargo xtask kernel (it sets RUST_KERNEL_PACKAGE and WORK_DIR)" >&2
	echo "steps: $ALL_STEPS" >&2
	exit 2
}

dispatch() {
	case "$1" in
	image | clean | initramfs | toolchain | libs | up | smp)
		timed "$1" "step_$1"
		;;
	all) for step in $ALL_STEPS; do dispatch "$step"; done ;;
	*) usage ;;
	esac
}

[ "$#" -gt 0 ] || usage
for step in "$@"; do
	dispatch "$step"
done

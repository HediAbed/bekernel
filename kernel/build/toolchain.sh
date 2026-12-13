#!/usr/bin/env bash
set -euo pipefail

root=/repo
work=/work
vendor="$work/vendor"
toolchain="$vendor/toolchain/bin"
llvm_source="$vendor/src/llvm22"
lld_build="$vendor/build/lld22"
jobs="${JOBS:-$(nproc)}"

LLVM_REPO=https://github.com/llvm/llvm-project.git
LLVM_TAG=llvmorg-22.1.8
LLVM_COMMIT=ca7933e47d3a3451d81e72ac174dcb5aa28b59d1
MIN_CLANG_MAJOR=21
BINARYEN_VERSION=133
BINARYEN_SHA256=2dc9c7813f5375db93d96ead4b78222fcc3e2677bbb832297af4797782a37489
DOWNLOAD_RETRIES=3
LLD_RECIPE_FILE=bekernel-recipe

need_clang() {
	local major
	major="$(clang --version 2>/dev/null | sed -n 's/.*clang version \([0-9]*\).*/\1/p' | head -1)"
	if [ "${major:-0}" -lt "$MIN_CLANG_MAJOR" ]; then
		echo "need clang >= $MIN_CLANG_MAJOR, have ${major:-none}" >&2
		exit 1
	fi
}

fetch_verified() {
	local url="$1" file="$2" sum="$3"
	if [ -f "$file" ] && echo "$sum  $file" | sha256sum -c --status; then
		return 0
	fi
	mkdir -p "$(dirname "$file")"
	curl -fL --retry "$DOWNLOAD_RETRIES" -o "$file.part" "$url"
	if ! echo "$sum  $file.part" | sha256sum -c --status; then
		echo "checksum mismatch for $url" >&2
		rm -f "$file.part"
		return 1
	fi
	mv "$file.part" "$file"
}

apply_linker_patches() {
	if git -C "$llvm_source" log --oneline -3 | grep -q "linker scripts"; then
		return 0
	fi
	if ! git -C "$llvm_source" -c user.name=bekernel -c user.email=bekernel@localhost am "$root"/kernel/linker/*.patch; then
		git -C "$llvm_source" am --abort || true
		echo "the linker patches did not apply" >&2
		return 1
	fi
}

fetch_llvm_source() {
	[ ! -d "$llvm_source/lld/wasm" ] || return 0
	mkdir -p "$vendor/src"
	rm -rf "$llvm_source.tmp"
	git -c advice.detachedHead=false clone --depth 1 --branch "$LLVM_TAG" --filter=blob:none --sparse "$LLVM_REPO" "$llvm_source.tmp"
	git -C "$llvm_source.tmp" sparse-checkout set llvm lld cmake third-party libunwind/include
	if [ "$(git -C "$llvm_source.tmp" rev-parse HEAD)" != "$LLVM_COMMIT" ]; then
		echo "$LLVM_TAG is not $LLVM_COMMIT" >&2
		exit 1
	fi
	mv "$llvm_source.tmp" "$llvm_source"
}

lld_cmake_arguments() {
	echo -DCMAKE_BUILD_TYPE=Release -DLLVM_ENABLE_PROJECTS=lld -DLLVM_TARGETS_TO_BUILD=WebAssembly \
		-DLLVM_ENABLE_ASSERTIONS=ON -DCMAKE_C_COMPILER="$(command -v clang)" -DCMAKE_CXX_COMPILER="$(command -v clang++)" \
		-DLLVM_USE_LINKER=lld -DLLVM_INCLUDE_TESTS=OFF -DLLVM_INCLUDE_BENCHMARKS=OFF \
		-DLLVM_INCLUDE_EXAMPLES=OFF -DLLVM_ENABLE_ZSTD=OFF -DLLVM_ENABLE_LIBXML2=OFF -DLLVM_APPEND_VC_REV=OFF
}

configure_lld() {
	local recipe stamp
	recipe="$(lld_cmake_arguments)"
	stamp="$(echo "$recipe" | sha256sum | cut -d' ' -f1)"
	if [ "$(cat "$lld_build/$LLD_RECIPE_FILE" 2>/dev/null || true)" = "$stamp" ]; then
		return 0
	fi
	rm -rf "$lld_build"
	cmake -G Ninja -S "$llvm_source/llvm" -B "$lld_build" $recipe
	echo "$stamp" >"$lld_build/$LLD_RECIPE_FILE"
}

build_toolchain() {
	local tool
	need_clang
	fetch_llvm_source
	apply_linker_patches
	configure_lld
	ninja -C "$lld_build" -j"$jobs" lld
	mkdir -p "$toolchain"
	for tool in clang llvm-ar llvm-nm llvm-objcopy llvm-objdump llvm-ranlib llvm-readelf llvm-strip; do
		ln -sf "$(command -v "$tool")" "$toolchain/$tool"
	done
	ln -sf "$lld_build/bin/lld" "$toolchain/wasm-ld"
}

fetch_binaryen() {
	local version="version_$BINARYEN_VERSION" archive
	archive="binaryen-$version-x86_64-linux.tar.gz"
	fetch_verified "https://github.com/WebAssembly/binaryen/releases/download/$version/$archive" \
		"$vendor/downloads/$archive" "$BINARYEN_SHA256"
	mkdir -p "$vendor/toolchain"
	tar xzf "$vendor/downloads/$archive" -C "$vendor/toolchain"
	ln -sfn "binaryen-$version" "$vendor/toolchain/binaryen"
}

build_toolchain
fetch_binaryen

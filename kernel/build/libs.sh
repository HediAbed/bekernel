#!/usr/bin/env bash
set -euo pipefail

out="$1"
target_dir="$2"
package="$3"
extra_features="${4:-}"

repo=/repo
base_features="+bulk-memory,+bulk-memory-opt,+mutable-globals,+nontrapping-fptoint,+sign-ext"
atomics_feature="+atomics"
wasm_target=wasm64-unknown-unknown
wasm_flags="-C relocation-model=static"
multi_cpu_feature="multi-cpu"
library_name="${package//-/_}"
library_file="lib$library_name.a"
member_pattern="^$library_name-"
allowed_undefined="^(__stack_pointer|__indirect_function_table|(_RNv[A-Za-z0-9_]+)?kw_host_jit_[a-z]+)$"

export CARGO_PROFILE_RELEASE_PANIC=abort
export CARGO_PROFILE_RELEASE_LTO=true
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_STRIP=true

wasm_features() {
	if [ "$1" = smp ]; then
		echo "$base_features,$atomics_feature"
	else
		echo "$base_features"
	fi
}

build_library() {
	local variant="$1" features=() flags=()
	[ "$variant" = smp ] && features+=("$multi_cpu_feature")
	[ -z "$extra_features" ] || features+=("$extra_features")
	[ "${#features[@]}" -eq 0 ] || flags=(--features "$(IFS=,; echo "${features[*]}")")
	RUSTFLAGS="-C target-feature=$(wasm_features "$variant") $wasm_flags" \
		cargo rustc --manifest-path "$repo/Cargo.toml" --package "$package" \
		--target-dir "$target_dir/kernel-$variant" --release --lib --ignore-rust-version --locked \
		--crate-type staticlib "${flags[@]}" --target "$wasm_target" -Zbuild-std=core
}

trim_library() {
	local library="$1" trimmed="$2" work kept=() member name unexpected
	work="$(mktemp -d)"
	trap 'rm -rf "$work"' RETURN
	(cd "$work" && llvm-ar x "$library")
	for member in "$work"/*.o; do
		name="$(basename "$member")"
		[[ "$name" =~ $member_pattern ]] || continue
		unexpected="$(llvm-nm --undefined-only --format=just-symbols "$member" | grep -Ev "$allowed_undefined" || true)"
		if [ -n "$unexpected" ]; then
			echo "$name needs symbols the trimmed library does not define: $unexpected" >&2
			return 1
		fi
		kept+=("$member")
	done
	[ "${#kept[@]}" -gt 0 ]
	rm -f "$trimmed"
	llvm-ar rcs "$trimmed" "${kept[@]}"
}

mkdir -p "$out"
cd "$repo"
for variant in up smp; do
	build_library "$variant"
	trim_library "$target_dir/kernel-$variant/$wasm_target/release/$library_file" "$out/libkwemu-$variant.a"
done

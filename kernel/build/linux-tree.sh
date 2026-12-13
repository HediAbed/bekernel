#!/usr/bin/env bash
set -euo pipefail

directory="${1:?the directory of the kernel tree}"
repository="${2:?the repository to fetch the kernel from}"
reference="${3:?the commit or the tag the kernel starts from}"
patches="${4:?the directory of the patches to apply on it}"

COMMITTER_NAME=bekernel
COMMITTER_EMAIL=bekernel@localhost
COMMITTER_DATE="@0 +0000"
COMMIT_ID_PATTERN='^[0-9a-f]{40}$'
FETCH_DEPTH=1
FAILED_PATCH_MARKER="does not apply:"
NO_GIT_CONFIGURATION=/dev/null

export GIT_COMMITTER_NAME="$COMMITTER_NAME" GIT_COMMITTER_EMAIL="$COMMITTER_EMAIL" GIT_COMMITTER_DATE="$COMMITTER_DATE"

in_tree() {
	GIT_CONFIG_GLOBAL="$NO_GIT_CONFIGURATION" GIT_CONFIG_SYSTEM="$NO_GIT_CONFIGURATION" git -C "$directory" "$@"
}

has_commit() {
	[[ "$reference" =~ $COMMIT_ID_PATTERN ]] && in_tree cat-file -e "$reference^{commit}" 2>/dev/null
}

fetch_base() {
	if has_commit; then
		base="$reference"
		return
	fi
	git -C "$directory" fetch --quiet --no-tags --depth "$FETCH_DEPTH" "$repository" "$reference"
	base="$(in_tree rev-parse 'FETCH_HEAD^{commit}')"
}

reset_tree() {
	if [ -d "$directory/.git/rebase-apply" ]; then
		in_tree am --abort
	fi
	in_tree -c advice.detachedHead=false checkout --quiet --force --detach "$base"
	in_tree clean --quiet -fdx
}

apply_patches() {
	local patch
	shopt -s nullglob
	for patch in "$patches"/*.patch; do
		if ! in_tree am --quiet "$patch"; then
			echo "$FAILED_PATCH_MARKER $(basename "$patch")" >&2
			return 1
		fi
	done
}

mkdir -p "$directory"
[ -e "$directory/.git" ] || in_tree init --quiet
fetch_base
reset_tree
apply_patches

#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
output="${1:?usage: build.sh OUTPUT_CPIO}"

exec python3 "$here/pack.py" "$here" "$output"

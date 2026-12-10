#!/usr/bin/env bash
set -euo pipefail

packaging_dir=$(cd "$(dirname "$0")" && pwd)
report=$(realpath "$SCAN_REPORT")
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

cd "$SCAN_SOURCE"
cargo metadata --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu \
    > "$scratch/metadata.json"
git rev-parse HEAD > "$report/sha"
git write-tree > "$report/tree"
python3 "$packaging_dir/security-report.py" "$report" "$scratch/metadata.json" \
    | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"

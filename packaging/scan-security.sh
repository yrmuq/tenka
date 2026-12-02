#!/usr/bin/env bash
set -euo pipefail

packaging_dir=$(cd "$(dirname "$0")" && pwd)
report=$(realpath -m "$SCAN_REPORT")
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

source "$packaging_dir/trivy-pins.env"
archive="trivy_${TRIVY_VERSION}_Linux-64bit.tar.gz"
curl --fail --silent --show-error --location --retry 3 \
    "https://github.com/aquasecurity/trivy/releases/download/v$TRIVY_VERSION/$archive" \
    --output "$scratch/$archive"
printf '%s  %s\n' "$TRIVY_SHA256" "$scratch/$archive" | sha256sum --check
tar -xzf "$scratch/$archive" -C "$scratch" trivy
mkdir -p "$report"

cd "$SCAN_SOURCE"
export TRIVY_CACHE_DIR="$scratch/cache"
"$scratch/trivy" fs --download-db-only --no-progress --timeout 12m .
"$scratch/trivy" fs --skip-db-update --no-progress --timeout 12m --scanners vuln \
    --list-all-pkgs --format json --output "$report/trivy.json" .
cargo metadata --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu \
    > "$scratch/metadata.json"
git rev-parse HEAD > "$report/sha"
git write-tree > "$report/tree"
python3 "$packaging_dir/security-report.py" "$report" "$scratch/metadata.json" \
    | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"

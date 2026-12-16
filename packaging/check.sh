#!/bin/sh
set -eu

if ! command -v cmake >/dev/null 2>&1 || ! command -v g++ >/dev/null 2>&1; then
    sh shared-ci/desktop/install.sh cmake g++
fi

cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
find packaging -name '*.sh' -exec sh -c 'for script do sh -n "$script" || exit 1; done' sh {} +
PYTHONDONTWRITEBYTECODE=1 python3 -m py_compile packaging/collect-notices.py
desktop-file-validate packaging/io.github.yrmuq.tenka.desktop

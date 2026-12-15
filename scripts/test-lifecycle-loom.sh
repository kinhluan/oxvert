#!/usr/bin/env bash
set -euo pipefail

export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--cfg loom --check-cfg=cfg(loom)"
cargo test -p oxvert-core loom_tests -- --nocapture

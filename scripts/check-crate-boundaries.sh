#!/usr/bin/env bash
# Fail when the workspace crate graph drifts from RFC-0003.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
meta=$(mktemp)
trap 'rm -f "$meta"' EXIT

python3 "$root/scripts/test_crate_boundaries.py" -q

# cargo metadata resolves every target platform, so it needs manifests that
# `cargo test` on this host never downloads (loom pulls Windows-only and
# cfg-gated crates). Fetch them first; metadata itself stays offline.
cargo fetch --locked --manifest-path "$root/Cargo.toml"

# --all-features puts optional dependencies into resolve.nodes.
# The checker follows those resolved package ids and ignores inactive ones.
cargo metadata --format-version 1 --offline --all-features \
  --manifest-path "$root/Cargo.toml" >"$meta"
python3 "$root/scripts/check_crate_boundaries.py" \
  --metadata "$meta" \
  --rfc "$root/docs/rfc/0100-multi-reactor-runtime.md" \
  --build "$root/crates/oxvert-core/BUILD.bazel" \
  --build "$root/crates/oxvert-eventbus/BUILD.bazel" \
  --build "$root/crates/oxvert/BUILD.bazel"

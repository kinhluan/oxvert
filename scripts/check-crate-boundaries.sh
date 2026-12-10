#!/usr/bin/env bash
# Fail when the workspace crate graph drifts from RFC-0003.
set -euo pipefail

fail() {
  echo "crate boundary check failed: $1" >&2
  exit 1
}

core="crates/oxvert-core/Cargo.toml"
bus="crates/oxvert-eventbus/Cargo.toml"
facade="crates/oxvert/Cargo.toml"

[[ -f "$core" ]] || fail "missing $core"
[[ -f "$bus" ]] || fail "missing $bus"
[[ -f "$facade" ]] || fail "missing $facade"

if grep -q "oxvert-eventbus" "$core"; then
  fail "oxvert-core must not depend on oxvert-eventbus"
fi
if grep -E -q 'path[[:space:]]*=[[:space:]]*"(\.\./)+oxvert"' "$core"; then
  fail "oxvert-core must not depend on the oxvert facade"
fi
if ! grep -q "oxvert-core" "$bus"; then
  fail "oxvert-eventbus must depend on oxvert-core"
fi
if ! grep -q "oxvert-core" "$facade" || ! grep -q "oxvert-eventbus" "$facade"; then
  fail "oxvert must depend on oxvert-core and oxvert-eventbus"
fi

while IFS= read -r manifest; do
  if grep -q "tokio" "$manifest"; then
    fail "$manifest must not depend on tokio yet"
  fi
done < <(find . -name Cargo.toml -not -path "./.superpowers/*")

echo "crate boundaries ok"

#!/usr/bin/env bash
# Produce one RFC-0600 M0 runtime-series record as Markdown on stdout.
#
#   ./scripts/m0-baseline.sh --machine-idle > docs/benchmarks/results/<file>.md
#
# --machine-idle is the operator's statement that no other benchmark is
# running. The script cannot verify it, so it refuses to run without it.
# The record is not a threshold and is not compared with another OS family.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

if [[ "${1:-}" != "--machine-idle" ]]; then
  echo "usage: $0 --machine-idle   (operator confirms no other benchmark runs)" >&2
  exit 2
fi
if [[ -n "$(git status --porcelain)" ]]; then
  echo "working tree is dirty; a record must name one committed revision" >&2
  exit 2
fi

build_cmd="cargo build --release --locked -p oxvert --example m0_baseline"
$build_cmd >&2

# Load average (1, 5, 15 min) around the run makes the idle statement
# checkable after the fact. It is recorded, not used as a pass line.
load_average() { uptime | sed -E 's/.*load averages?: //; s/,? +/ \/ /g'; }
load_before=$(load_average)
results=$("$root/target/release/examples/m0_baseline" all)
load_after=$(load_average)

case "$(uname -s)" in
  Darwin)
    cpu=$(sysctl -n machdep.cpu.brand_string)
    cpus=$(sysctl -n hw.ncpu)
    ram_bytes=$(sysctl -n hw.memsize)
    os="macOS $(sw_vers -productVersion) ($(sw_vers -buildVersion))"
    linker="cc: $(cc --version 2>&1 | sed -n 1p); ld: $(ld -v 2>&1 | sed -n 1p)"
    power=$(pmset -g batt | sed -n "1s/.*from '\(.*\)'.*/\1/p")
    ;;
  Linux)
    cpu=$(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2- | sed 's/^ *//')
    cpus=$(nproc)
    ram_bytes=$(($(grep MemTotal /proc/meminfo | awk '{print $2}') * 1024))
    os="$(. /etc/os-release && echo "$PRETTY_NAME") kernel $(uname -r)"
    linker="cc: $(cc --version 2>&1 | sed -n 1p)"
    power="not recorded on Linux"
    ;;
  *)
    echo "unsupported OS: $(uname -s)" >&2
    exit 2
    ;;
esac

cat <<EOF
# M0 runtime baseline — $(date -u +%Y-%m-%d)

Method: RFC-0600 M0 runtime series. These values are a record, not a budget
or a CI gate.

## Record

| Field | Value |
|---|---|
| Commit | \`$(git rev-parse HEAD)\` |
| Date (UTC) | $(date -u +%Y-%m-%dT%H:%M:%SZ) |
| CPU | $cpu |
| CPU count | $cpus |
| RAM | $((ram_bytes / 1024 / 1024 / 1024)) GiB |
| OS | $os |
| Linker | $linker |
| Cargo command | \`$build_cmd\` |
| Profile | release, workspace default (no lto/codegen-units experiment) |
| Cargo.lock sha256 | \`$(shasum -a 256 Cargo.lock | cut -d' ' -f1)\` |
| Cache state | warm (runtime series; build time is not measured here) |
| Workload | m0_baseline all |
| Reactors / features | 1 / default |
| Container limits | none |
| Power source | $power |
| Error count | 0 (the harness exits non-zero on any invalid sample) |
| Machine idle | operator statement: no other benchmark was running |
| Load average before run (1 / 5 / 15 min) | $load_before |
| Load average after run (1 / 5 / 15 min) | $load_after |

\`rustc -vV\`:

\`\`\`text
$(rustc -vV)
\`\`\`

## Results

Durations are nanoseconds from \`std::time::Instant\`. RSS is KiB.

\`\`\`text
$results
\`\`\`
EOF

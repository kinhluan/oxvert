#!/usr/bin/env bash
# Produce one RFC-0600 M0 runtime-series record as Markdown on stdout.
#
#   ./scripts/m0-baseline.sh --machine-idle > docs/benchmarks/results/<file>.md
#
# --machine-idle is the operator's statement that no other benchmark is
# running. The script cannot verify it, so it refuses to run without it.
#
# The harness runs OXVERT_BENCH_RUNS times (default 3, the RFC-0600 run
# count). Each metric is summarized across runs: the median of the run
# medians, and the ratio of the largest run median to the smallest. A timing
# metric whose ratio exceeds 1.20 is reported as unstable, not as a baseline.
#
# On Linux, OXVERT_BENCH_CPU=<list> pins the harness with `taskset -c`. A
# stable timing metric counts as a baseline only when the pinned CPU also
# reports the `performance` governor; an unknown governor (for example on a
# cloud VM) keeps timing informative, as RFC-0600 requires.
# macOS cannot pin a process to performance cores, so its timing figures are
# informative only under RFC-0600.
#
# No figure is a threshold, and a record is not compared with another OS.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

runs=${OXVERT_BENCH_RUNS:-3}
max_ratio=1.20

if [[ "${1:-}" != "--machine-idle" ]]; then
  echo "usage: $0 --machine-idle   (operator confirms no other benchmark runs)" >&2
  exit 2
fi
if [[ -n "$(git status --porcelain)" ]]; then
  echo "working tree is dirty; a record must name one committed revision" >&2
  exit 2
fi

runner=()
case "$(uname -s)" in
  Darwin)
    cpu=$(sysctl -n machdep.cpu.brand_string)
    cpus=$(sysctl -n hw.ncpu)
    ram_bytes=$(sysctl -n hw.memsize)
    os="macOS $(sw_vers -productVersion) ($(sw_vers -buildVersion))"
    linker="cc: $(cc --version 2>&1 | sed -n 1p); ld: $(ld -v 2>&1 | sed -n 1p)"
    pinning="none (macOS cannot pin to performance cores; timing is informative only)"
    pinned=no
    ;;
  Linux)
    cpu=$(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2- | sed 's/^ *//')
    cpus=$(nproc)
    ram_bytes=$(($(grep MemTotal /proc/meminfo | awk '{print $2}') * 1024))
    os="$(. /etc/os-release && echo "$PRETTY_NAME") kernel $(uname -r)"
    virt=$(systemd-detect-virt 2>/dev/null || true)
    os+=", virtualization ${virt:-unknown}"
    linker="cc: $(cc --version 2>&1 | sed -n 1p)"
    if [[ -n "${OXVERT_BENCH_CPU:-}" ]]; then
      first_cpu=${OXVERT_BENCH_CPU%%[,-]*}
      governor=$(cat "/sys/devices/system/cpu/cpu${first_cpu}/cpufreq/scaling_governor" 2>/dev/null || echo unknown)
      pinning="taskset -c $OXVERT_BENCH_CPU, governor $governor"
      runner=(taskset -c "$OXVERT_BENCH_CPU")
      if [[ "$governor" == performance ]]; then
        pinned=yes
      else
        pinning+=" (no fixed frequency governor; timing is informative only)"
        pinned=no
      fi
    else
      pinning="none"
      pinned=no
    fi
    ;;
  *)
    echo "unsupported OS: $(uname -s)" >&2
    exit 2
    ;;
esac

# Power state on a laptop changes core placement and frequency. The second
# line of `pmset -g batt` carries the charge and the charging state.
power_state() {
  if [[ "$(uname -s)" == Darwin ]]; then
    local batt source state
    batt=$(pmset -g batt)
    source=$(sed -n "1s/.*from '\\(.*\\)'.*/\\1/p" <<<"$batt")
    state=$(sed -n '2p' <<<"$batt" | cut -f2 | cut -d';' -f1-2 | sed 's/;/,/')
    echo "${source}${state:+ ($state)}"
  else
    echo "not recorded on Linux"
  fi
}

# Load average (1, 5, 15 min) makes the idle statement checkable afterwards.
load_average() { uptime | sed -E 's/.*load averages?: //; s/,? +/ \/ /g'; }

build_cmd="cargo build --release --locked -p oxvert --example m0_baseline"
$build_cmd >&2

outputs=()
loads_before=()
loads_after=()
powers=()
for ((run = 1; run <= runs; run++)); do
  powers[run]=$(power_state)
  loads_before[run]=$(load_average)
  outputs[run]=$(${runner[@]+"${runner[@]}"} "$root/target/release/examples/m0_baseline" all)
  loads_after[run]=$(load_average)
done

value() { sed -n "s/^$1: //p" <<<"${outputs[$2]}"; }

# One summary row: per-run values, median across runs, max/min ratio, status.
# Idle metrics are values; a ratio is meaningless for a fraction near zero.
# A stable timing metric is a baseline only on a pinned machine (RFC-0600).
summary_row() {
  local label=$1 key=$2 timing=$3 run
  for ((run = 1; run <= runs; run++)); do value "$key" "$run"; done |
    awk -v label="$label" -v timing="$timing" -v limit="$max_ratio" -v pinned="$pinned" '
      { v[NR] = $1 + 0; cells = cells " | " $1 }
      END {
        n = NR
        for (i = 2; i <= n; i++) {
          t = v[i]
          for (j = i - 1; j >= 1 && v[j] > t; j--) v[j + 1] = v[j]
          v[j + 1] = t
        }
        median = (n % 2) ? v[(n + 1) / 2] : (v[n / 2] + v[n / 2 + 1]) / 2
        shown = (timing == "yes" || median == int(median)) ? sprintf("%.0f", median) : sprintf("%.6f", median)
        if (timing == "yes") {
          ratio = (v[1] > 0) ? v[n] / v[1] : 0
          status = (ratio > limit) ? "unstable" : (pinned == "yes") ? "baseline" : "informative"
          printf "| %s%s | %s | %.2f | %s |\n", label, cells, shown, ratio, status
        } else {
          printf "| %s%s | %s | n/a | baseline |\n", label, cells, shown
        }
      }'
}

header_cells=""
divider_cells=""
for ((run = 1; run <= runs; run++)); do
  header_cells+=" | Run $run"
  divider_cells+="|---"
done

cat <<EOF
# M0 runtime record — $(date -u +%Y-%m-%d)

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
| CPU pinning | $pinning |
| Runs | $runs |
| Stability limit | largest run median / smallest run median <= $max_ratio |
| Error count | 0 (the harness exits non-zero on any invalid sample) |
| Machine idle | operator statement: no other benchmark was running |

\`rustc -vV\`:

\`\`\`text
$(rustc -vV)
\`\`\`

## Summary across runs

Durations are nanoseconds from \`std::time::Instant\`. RSS is KiB.

| Metric${header_cells} | Median of runs | Max/min | Status |
|---${divider_cells}|---|---|---|
$(summary_row "Runtime startup-to-ready median (ns)" startup_to_ready_median_ns yes)
$(summary_row "Dispatch latency median (ns)" dispatch_latency_median_ns yes)
$(summary_row "CPU per dispatch (ns)" cpu_per_dispatch_ns yes)
$(summary_row "Process cold start median (ns)" process_cold_start_median_ns yes)
$(summary_row "Idle RSS median (KiB)" idle_rss_kib_median no)
$(summary_row "Idle CPU median (fraction of one core)" idle_cpu_fraction_median no)

## Runs
EOF

for ((run = 1; run <= runs; run++)); do
  cat <<EOF

### Run $run

- Power: ${powers[run]}
- Load average (1 / 5 / 15 min): ${loads_before[run]} before, ${loads_after[run]} after

\`\`\`text
${outputs[run]}
\`\`\`
EOF
done

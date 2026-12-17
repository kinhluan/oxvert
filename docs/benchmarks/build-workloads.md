# Proposed M0 build-baseline workloads

**Status:** Proposed supplemental workload definition for RFC-0600
**Created:** 2026-12-16

RFC-0600 already defines the shared record fields, cache states, reset rules, three timed samples, and median. This document specifies which current targets and edits fill the clean and incremental build rows. It adds no measurement, threshold, or CI gate. Review this workload definition before treating a result as an M0 build baseline.

## Series and environment

The three rows in `docs/benchmarks/README.md` describe developer iteration, so the proposed Cargo series uses the workspace's default `dev` profile. A release-profile build is a separate workload and must not be substituted into these rows.

Use the same dedicated Linux machine for the three rows, pin each build to the same fixed CPU set, set and record the `performance` governor, and run no other build or benchmark at the same time. Record the commit, Rust and Bazel toolchains, linker, CPU/RAM, OS, lockfile hashes, exact command, profile, cache state, CPU affinity, governor, and all three sample times as RFC-0600 requires.

Cargo and Bazel are separate series. Do not combine their samples or compare their numbers as though their cache models were equivalent. The current sample target is the facade runtime example:

- Cargo: `oxvert` example `runtime`.
- Bazel: `//crates/oxvert:runtime`.

This small example exercises the facade and runtime/context path. It is a repository fixture, not a representative downstream application.

Measure a command with a monotonic clock around the child process. For example, a small Python runner may do:

```python
import subprocess
import time

start = time.monotonic_ns()
result = subprocess.run(command, check=False)
elapsed_ns = time.monotonic_ns() - start
print(f"elapsed_ns: {elapsed_ns}")
raise SystemExit(result.returncode)
```

The runner, its version, and the exact argument vector are part of the record. The timed interval excludes checkout, cache preparation, source edits, and restoration.

## Clean sample application build

For each of three samples, use the same committed source tree and a new empty build output directory. Do not delete or overwrite the developer's existing `target` directory. For Cargo, run:

```sh
CARGO_TARGET_DIR=/tmp/oxvert-clean-sample-N cargo build --locked -p oxvert --example runtime
```

Replace `N` with a different fresh directory for each sample. There must be no shared compiler cache unless the record names it; the proposed baseline has none. Time the command with the monotonic runner above. A failed build invalidates that sample. Report all three successful durations and their median.

For Bazel, use a fresh output root for every sample and run `bazelisk build //crates/oxvert:runtime`. Record the exact output-root setup, daemon state, Bazel version, and cache state. A remote-cache hit is not a clean compile; record it as a separate cache-hit workload.

## Incremental business-logic build

Each sample starts from a warm successful build of the same target. Apply the same fixed edit to `crates/oxvert/examples/runtime.rs`, then time the rebuild. The edit must change example behavior while preserving the dependency graph, public API, and build configuration. Record the patch contents or its hash.

The proposed fixture edit is:

```diff
-    println!("context {context_id}: {results:?}");
+    println!("runtime context {context_id}: {results:?}");
```

Cargo command after applying the edit:

```sh
CARGO_TARGET_DIR=/tmp/oxvert-incremental-business-N cargo build --locked -p oxvert --example runtime
```

For each of three samples, restore the same source commit and warm base cache, apply the same edit, and then time the command. Do not reuse the cache after the timed edit for the next sample. Use the matching Bazel target and an independently restored output root for its separate series.

## Incremental event-handler build

There is no event-bus or event-handler API in M0. Keep **Incremental event handler build** marked `not measured` until M2 provides a real handler target and example. At that point, define and review an edit that changes handler logic without changing dependencies or schemas. Do not create a synthetic handler fixture and report it as an M0 event-handler baseline.

## Interpretation

- These are reproducible observations, not pass/fail limits. The concept's aspirational times remain aspirational.
- The clean workload measures a small repository example, not a representative application.
- Incremental results apply only to the exact edit, target, profile, cache state, and build system recorded.
- Changing the target or edit starts a new workload series.
- RFC-0600 owns the common record protocol. RFC-0603, when drafted and reviewed, owns Cargo/Bazel build strategy and any later changes to comparing their workloads.

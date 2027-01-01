# Proposed M0 build-baseline procedure

**Status:** Proposed procedure under RFC-0600. It does not change RFC-0600.
**Created:** 2026-12-16

RFC-0600's "Build series" owns the build workloads: the commands, the cache states, the restore rules, three timed samples, and the median. This page does not add or replace a workload. It records only what RFC-0600 leaves to each record: the one source edit for the `incremental` state, how dependencies are fetched outside the timed interval, the environment, and how the results map onto the rows in [benchmarks/README.md](README.md). It adds no measurement, threshold, or CI gate. Review this procedure before treating a result as an M0 build baseline.

## Workloads

The Cargo compatibility series is exactly RFC-0600's two commands, each a separate workload:

- `cargo check --workspace`
- `cargo build --workspace --timings`

Use the default `dev` profile. A release build is a separate record and needs the extra fields RFC-0600 names for it. Each workload is recorded in the `clean` and `incremental` cache states. A `warm` record is optional for M0.

Bazel is a separate series. Until RFC-0603 defines Bazel build strategy, the proposed Bazel workload is `bazelisk build //...` with the fields RFC-0600 lists for Bazel. Do not combine Bazel and Cargo samples, and do not compare their numbers as though their cache models were equivalent. A remote-cache hit is not a clean compile.

## Dependencies outside the timed interval

Fetching crates is preparation, not compilation. Before the first sample, run `cargo fetch --locked` untimed. Run each timed command with `--locked --offline` appended. These flags do not change what is compiled; they make a missing download fail the sample instead of adding network time to it. Record the full argument vector.

## Environment

Prefer a dedicated Linux machine: pin each build to the same fixed CPU set and set the `performance` governor.

Without one, a hosted VM may supply the M0 record, if the [pending RFC-0600 correction](../rfc/0600-benchmark-methodology.md#build-baseline-separate-decision) is accepted. Take every Cargo sample of that record in one job on one VM, because another job may get a different CPU model. Such a record describes one machine and is not compared with another record.

In both cases, run no other build or benchmark at the same time. Report the largest sample divided by the smallest for each workload and cache state. Record the commit, Rust and Bazel toolchains, linker, CPU and RAM, OS, lockfile hashes, exact command, profile, cache state, CPU affinity, governor (or `unknown`), virtualization type, and all three sample times, as RFC-0600 requires.

Measure each command with a monotonic clock around the child process. For example:

```python
import subprocess
import time

start = time.monotonic_ns()
result = subprocess.run(command, check=False)
elapsed_ns = time.monotonic_ns() - start
print(f"elapsed_ns: {elapsed_ns}")
raise SystemExit(result.returncode)
```

The runner and its version are part of the record. A failed command invalidates that sample.

## Clean state

RFC-0600 requires an empty `target` directory before each sample. To avoid deleting a developer's own build output, point each sample at a new empty directory instead, for example `CARGO_TARGET_DIR=/tmp/oxvert-clean-N` with a different `N` per sample. That is the same empty-target condition. No extra compiler cache is used; if one is, the record names it.

## Incremental state: the recorded edit

RFC-0600 requires one recorded source edit. The proposed edit changes one string literal in `oxvert-core`, so that the core crate and every crate depending on it are rebuilt, without changing the dependency graph, the public API, or the build configuration:

```diff
--- a/crates/oxvert-core/src/runtime.rs
+++ b/crates/oxvert-core/src/runtime.rs
-            Self::AdmissionFull => "admission is full",
+            Self::AdmissionFull => "admission is full (no permit)",
```

Before each sample, restore the source base and that base's build cache, then apply the edit, as RFC-0600 specifies. Record the base commit and the patch, or its hash. Changing the edit starts a new series.

## Mapping onto the benchmark rows

The rows in [benchmarks/README.md](README.md) carry the concept's labels. The workspace has no sample application, so the records fill them as follows, and each record states the RFC-0600 workload it measured:

| Row | Filled by |
|---|---|
| Clean sample application build | `cargo build --workspace --timings`, `clean`. The workspace stands in for a sample application until one exists |
| Incremental business logic build | `cargo build --workspace --timings`, `incremental`, with the edit above |
| Incremental event handler build | Not measured. There is no event-handler API before M2. Do not fill it with a synthetic fixture |

`cargo check --workspace` results are recorded too, but do not fill these rows.

## Interpretation

- These are reproducible observations, not pass/fail limits. The concept's aspirational times remain aspirational.
- Incremental results apply only to the exact edit, profile, cache state, and build system recorded.
- RFC-0600 owns the record protocol and the workloads. A different command or target is an RFC-0600 amendment, not a change to this page.

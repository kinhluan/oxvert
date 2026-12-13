# RFC-0600 timing-stability amendment technical review — 2026-12-13

Reviewer: Claude (agent). This is technical evidence, not the maintainer decision.

## Scope and outcome

The review covers the amendment to RFC-0600 that adds the multi-run protocol, the timing-stability limit, and the platform rule, together with the matching changes to `scripts/m0-baseline.sh`. No blocking finding remains.

- **Evidence for the change.** On an Apple M1, startup and dispatch medians split into two levels between back-to-back runs (21 µs vs 53 µs startup). Forcing the harness onto efficiency cores with `taskpolicy -c background` reproduced the slower level (43–53 µs) in all three alternating pairs. With the battery charging, no run reached the slow level, but the run-to-run ratio was still 1.52 for startup and 2.95 for dispatch. A single run's median of 50 samples cannot detect this.
- **Run count.** Three runs match the runs already recorded, so the first record stays in the same series. A different count starts a new series.
- **Stability limit.** The 1.20 ratio of the largest to the smallest run median is a measurement-quality rule, not a performance target. It applies to the timing metrics only. Idle CPU is a fraction near zero, where a ratio has no meaning, so it is excluded. Idle RSS was stable within 1% across six runs.
- **Platform rule.** A timing baseline needs CPU pinning and a fixed frequency governor. macOS cannot pin a process to performance cores, so macOS timing figures are informative only. Idle metrics may be a baseline on any operating system, each OS family as its own series.
- **Script.**
  - Runs the harness `OXVERT_BENCH_RUNS` times (default 3).
  - Prints per-run values, the median across runs, the max/min ratio, and a status. A timing metric is `unstable` above the limit, `informative` when stable but unpinned, and `baseline` only when stable and pinned.
  - Records the power source and charging state, the load average for each run, and CPU pinning.
  - On Linux, pins with `taskset -c` when `OXVERT_BENCH_CPU` is set, and reads the governor of the first pinned CPU.

## Validation

- `bash -n` and shellcheck passed. Shellcheck reported only SC1091, an informational note on sourcing `/etc/os-release`.
- The summary arithmetic was checked against the recorded runs: medians 21125, 32166 and 24521 give a ratio of 1.52 and the status `unstable`.
- Large nanosecond values print as integers, not in exponent form.
- Full script runs on macOS with two runs completed and produced well-formed records. The first full run exposed two defects, both fixed before this review: medians printed with decimals, and stable unpinned timing was labelled `baseline`. A direct test of the summary function gives `informative` unpinned and `baseline` pinned for the same values.

## Limits and risks

- The Linux pinning path has not been run. CI compiles the harness but does not run the script.
- The governor check reads only the first CPU of the pin list.
- The 1.20 limit is a judgement. A pinned Linux machine may show that a tighter limit is achievable; changing it starts a new series.
- The efficiency-core experiment shows that the slow level is consistent with core placement. It does not exclude other contributors such as frequency scaling.

## Maintainer decision

The maintainer's chat instruction to record acceptance is distinct from this review. It is recorded under the solo-maintainer procedure in RFC-0000, in a separate commit that does not change normative text.

# RFC-0600 benchmark methodology technical review — 2026-12-13

Reviewer: Claude (agent). This is technical evidence, not the maintainer decision. The maintainer explicitly asked for acceptance to be recorded. The RFC review record names the reviewed commit and pull request.

## Scope and outcome

Reviewed RFC-0600 at `a1680b450f6f5f60dfac2c4779b1230620bff665` (PR #6). The review covers the method text, the harness `crates/oxvert/examples/m0_baseline.rs`, and the wrapper `scripts/m0-baseline.sh`. No blocking finding remains. This review does not accept a budget, a CI gate, or any result.

- Protocol constants in the harness match the RFC table: 10 warmup, 50 samples, 5 idle processes, a 10 s idle interval, and one reactor.
- Runtime startup-to-ready times `Builder::build` only. `build` returns after `wait_startup` sees every reactor ready, so the sample ends at readiness, not at thread spawn. Stop happens outside the timed interval.
- Process cold start: both clock reads are in the parent, before the spawn and after the `ready` line is read. The child stops the runtime only after the parent closes its stdin.
- Dispatch latency: `execute` from the creating thread takes the cross-thread queued path. The callback reads the clock first and sends that reading last. The creating thread blocks on a channel, so only one callback is in flight and the creating thread does not spin. CPU per dispatch spans exactly the 50 recorded submits.
- Idle procedure: RSS comes from the operating system (`ps -o rss=` on macOS, `VmRSS` on Linux), not the allocator. CPU time is `getrusage(RUSAGE_SELF)` user plus system over the wall interval, and the record stores the numerator, the denominator, and the fraction.
- Invalid samples exit non-zero: startup error, watchdog expiry, an outcome other than `Stopped`, a live reactor thread, a bad `ready` line, and a non-zero child exit.
- The wrapper refuses a dirty tree and a run without the operator's idle statement. It writes every record field the RFC lists.

## Validation

At the reviewed commit: cargo fmt, Clippy with warnings denied (on all targets, so the example compiles on the Linux CI runner), the crate-boundary check, and `bazel test //...` all passed. CI on PR #6 passed both jobs. `./scripts/m0-baseline.sh --machine-idle` exited 0 on macOS and printed a complete record.

## Limits and risks

- CPU per dispatch counts both the creating thread and the reactor thread. It is a process cost per completed dispatch, not reactor-only cost.
- On macOS, `getrusage` has microsecond resolution. The 50-dispatch total is large enough that this is a small error, but sub-microsecond comparisons are not meaningful.
- Two macOS runs at nearly the same commit differed by about 3× for startup and dispatch. The earlier run was a quick check, and the later one ran just after a release build. The idle statement is the operator's claim. The script cannot verify it. Recording the load average with each record would make that claim checkable; the method does not yet require it.
- The harness is Cargo-only. A Bazel series is separate under the RFC and has no harness target yet.
- The Linux `/proc` RSS path is compiled in CI but has not been run.

## Maintainer decision

The maintainer's chat instruction to record acceptance is distinct from this review. It is recorded under the solo-maintainer procedure in RFC-0000. The commit that records it does not change normative text.

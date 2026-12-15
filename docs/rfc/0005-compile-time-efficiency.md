# RFC-0005 — Compile-time Efficiency

- Status: Accepted
- Authors: @kinh.luan
- Created: 2026-12-10
- Updated: 2026-12-10
- Depends on: 0003
- Tracking issue:
- Upstream reference (tag/commit/path): none

## Summary

Compile-time cost is a design constraint for OxVert. This RFC states the constraints. It does not turn the concept's unmeasured timings into CI gates. Measurement and enforcement belong to RFC-0601.

## Motivation

The concept makes compile-time efficiency a first-class constraint and warns against assuming that more crates, a full Tokio feature set, or mandatory macros are free.

## Goals and non-goals

Goals:

- Keep the default dependency set small.
- Forbid `tokio/full` as a default.
- Forbid mandatory procedural macros.
- Forbid mandatory `unsafe` in OxVert-owned core code.
- Keep aspirational timings out of CI until a baseline exists.

Non-goals:

- Choosing an MSRV number. That is RFC-0611.
- Publishing a measured baseline. That is RFC-0600 and RFC-0601.
- Adding Tokio to the workspace in this RFC.

## Upstream behavior and compatibility

None for this draft.

## Proposed design

Enable only the Tokio features a calling RFC names. `tokio/full` is not a default. Candidate dependencies from the concept are `tokio`, `bytes`, `thiserror`, `tracing`, and `tokio-util`. Each one needs a justification in the RFC that adds it.

Avoid propagating generics through the whole stack. Use type erasure or a non-generic internal function where a measured benefit outweighs allocation and dispatch cost. That tradeoff is not measured yet.

No OxVert feature requires a procedural macro. OxVert-owned core does not require `unsafe`.

Measure crate boundaries instead of assuming that more crates always compile faster. Use `cargo check` for fast feedback. Compare clean and incremental `cargo build --timings` when a baseline is taken.

`sccache`, the Cranelift backend, and alternative linkers are candidates to evaluate independently. They are not adopted here. Bazel may build and test the workspace beside Cargo. That path is not a measured baseline and does not make these aspirational timings a CI gate. Remote cache and remote execution stay unevaluated.

Aspirational figures from the concept, not CI gates and not measurements:

| Metric | Aspirational figure |
|---|---|
| Clean sample application build | < 30 s |
| Incremental business logic build | < 1 s |
| Incremental event handler build | < 2 s |
| Cold startup | < 50 ms |
| Mandatory procedural macros | 0 |
| Mandatory unsafe in OxVert-owned core | 0 |

Any future measurement records CPU, OS, Rust version, linker, profile, dependency versions, cache state, and workload, and separates clean, warm, incremental, and CI builds.

## Public API and examples

None for this draft.

## Normative semantics and invariants

- The workspace does not depend on `tokio/full`.
- No public OxVert API requires a procedural macro.
- OxVert-owned core does not add `unsafe` as a requirement of the design.
- A timing threshold enters CI only after RFC-0601 defines the measurement and a baseline exists.

## Concurrency, ownership and failure modes

None for this draft.

## Resource limits and shutdown

None for this draft.

## Compile-time and runtime impact

This RFC is the compile-time constraint. It records no runtime cost.

## Security and observability

None for this draft.

## Alternatives and trade-offs

Putting the aspirational timings into CI now would fail or pass for reasons the project has not measured. The concept says not to impose those thresholds until a reproducible baseline exists.

## Conformance tests and benchmarks

The boundary check walks the `cargo metadata --all-features` resolve graph by package id and rejects a resolved dependency on Tokio while RFC-0100 is not Accepted or Implemented. A later RFC-0100 change may add the features that RFC names and must update that check in the same change. Benchmark method and budget are RFC-0600 and RFC-0601, not this document.

## Migration / compatibility

None for this draft.

## Review record

| Date | Login | Decision | Reviewed commit | Pull request or issue |
|---|---|---|---|---|
| 2026-12-10 | kinhluan | Accepted | 1a67932ea517dc4a91a684b4e9c79217f4a5ab69 | https://github.com/kinhluan/oxvert/pull/1 |
| 2026-12-10 | kinhluan | Accepted | 78a5dd48464938fa6a911875be2aaa14e9bd9799 | https://github.com/kinhluan/oxvert/issues/3 |

The `1a67932ea517dc4a91a684b4e9c79217f4a5ab69` row records that commit only. Normative edits after that commit are not covered by that row. The latest row records the review of commit `78a5dd48464938fa6a911875be2aaa14e9bd9799`. RFC-0005 depends on RFC-0003, and the RFC-0003 row records the same commit and the same issue. The written review is [2026-12-10 Bazel beside Cargo review](../reviews/2026-12-10-bazel-beside-cargo-review.md). That review is not the decision.

## Unresolved questions

The MSRV number and the supported platform matrix remain open.

## References

- [oxvert-concept.md](../oxvert-concept.md) section 5
- RFC-0601, reserved for measurement and enforcement

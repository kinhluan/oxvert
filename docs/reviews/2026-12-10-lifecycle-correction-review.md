# Lifecycle correction technical review — 2026-12-10

Reviewer: Codex. This is technical evidence, not the maintainer decision. The maintainer explicitly requested approval recording and commit/push after implementation and validation. The separate RFC review records identify the existing reviewed commit and issue.

## Scope and outcome

Reviewed corrections after `f189960`: one atomic lifecycle word for close/admit, runtime-owned bounded panic reports, orphan-local cleanup, context-bound local destructors, and StoppedWithFailures. No blocking finding remains in the reviewed change. This does not declare M0 complete or establish performance results.

- Atomic admission and close modify the same word: successful CAS before close contributes to its count; CAS after close fails. The old two-location observation gap is removed.
- Reports are recorded directly on Shared, survive fire-and-forget context destruction, preserve serialized recording order, and have a configurable entry capacity with visible eviction count and drain API.
- Last-handle/last-unit context destruction schedules local cleanup on its owning reactor. Explicit close remains necessary for ownership cycles involving local values that retain context handles.
- Local destructor cleanup sets and restores current context and rejects recreation of its local map and submissions to that context.
- Shutdown/join report StoppedWithFailures after failed threads have exited, while submissions to failed reactors still return Failed.

## Validation

Cargo format, Clippy with warnings denied, 57 core tests, facade integration and package-name tests passed. Boundary checker: 31 tests passed. The runtime example completed with Stopped and zero reactors. Bazel: all 5 targets passed, 4 executed after rebuilding affected code and 1 reused cache. git diff --check passed.

The standalone reproduction now observes orphan locals freed before shutdown and a retained fire-and-forget panic report. Regression tests cover bounded report overflow/drain, zero report capacity, context identity during local destruction, repeated join after reactor failure and 128 close/admit races.

## Limits and risks

The concurrency regression is not exhaustive model checking or a Loom proof. Report capacity bounds entries, not bytes. Blocking/non-returning user code can still prevent reactor exit. API additions and changed context lifetime require downstream exhaustive matches and lifecycle assumptions to be reviewed. No remote upstream revalidation or runtime performance benchmark was performed. Bazel emitted an existing macOS deployment-target warning.

## Maintainer decision

The maintainer's chat instruction to record approval is distinct from this technical review. Record that decision under the solo-maintainer procedure in RFC-0000, citing the committed proposal and a real issue. The approval commit must not alter RFC normative text.

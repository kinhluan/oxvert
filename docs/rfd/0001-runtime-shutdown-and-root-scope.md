# RFD-0001: Should runtime shutdown close root scopes?

**Status:** Discussion
**Author(s):** @kinhluan
**Created:** 2026-12-15
**Related:** RFC-0100, RFC-0202, [Vert.x M1 ownership observations](../upstream/m1-resource-ownership.md), [Vert.x pin](../upstream/vertx-pin.md)

## Summary

Should `Runtime::shutdown(deadline)` close every open context root `ResourceScope` before stopping its reactors, using the shutdown deadline for cleanup?

This is an exploration of an existing open design question. RFC-0202 proposes that shutdown close root scopes, while RFC-0100 has not yet accepted that amendment. This RFD does not change either RFC and does not authorize implementation of the proposed behavior.

## Question

When an application shuts down the runtime, should OxVert own the ordering between resource cleanup and reactor termination, or should applications close scopes explicitly before calling shutdown?

The discussion should settle:

- whether all root scopes are included, including roots whose context handle was dropped;
- whether shutdown's deadline is the cleanup deadline, the caller's wait deadline, or both;
- how hook failures and reactor failure appear in shutdown's result;
- what a second shutdown call observes after an earlier caller times out;
- how task cancellation and scope hooks are ordered before reactor exit.

## Context

- RFC-0100 currently defines runtime shutdown and its timeout behavior. It does not yet require automatic root-scope closure.
- Current behavior: shutdown does not close scopes. When a context closes, its open scopes skip their hooks, and each skipped hook is reported as `HookSkippedContextClosed` in the runtime's bounded report queue.
- RFC-0202 defines context-bound scope trees and currently proposes that runtime shutdown close open root scopes before stopping reactors. Its cleanup deadline is distinct from each caller's wait deadline.
- OxVert scopes and hooks run on their context's reactor. A non-returning poll or destructor cannot be interrupted by a deadline.
- The implementation and accepted RFC text remain authoritative until RFC-0100 is amended and reviewed.

## Evidence and lessons

| Source and version | Observed fact | Possible lesson for OxVert | Limits of the comparison |
|---|---|---|---|
| Vert.x 5.2.4, pinned commit `52484be1a68f5edf858809e093ef98453af434e5`; `VertxImpl.java:929-950`, documented in [m0-contracts.md](../upstream/m0-contracts.md#cleanup) | Instance shutdown closes worker pools before calling `eventLoopGroup.shutdownGracefully(0, 10, TimeUnit.SECONDS)`. `CloseFuture` has no deadline and does not propagate hook failures, as detailed in [m1-resource-ownership.md](../upstream/m1-resource-ownership.md). | Cleanup ordering and the reactor's own termination bound are separate design choices; copying Vert.x's sequence alone would not supply OxVert's failure or deadline contract. | The upstream note records Vert.x behavior, not the semantics OxVert should adopt. The close-hook observations do not prove every runtime resource is owned by a `CloseFuture`. |
| Tokio 1.54.1, [`Runtime` shutdown docs](https://docs.rs/tokio/1.54.1/tokio/runtime/struct.Runtime.html#shutdown) | Dropping the runtime waits for spawned work to stop; this can take indefinitely. `shutdown_timeout` releases the caller after the timeout while outstanding work and threads may be leaked and continue running until their stopping conditions occur. | A timeout must say whether it stops cleanup, stops waiting, or allows work to outlive the runtime. OxVert must make ownership after timeout explicit. | Tokio's runtime owns its own scheduler and tasks; its shutdown methods are not a direct model for context-bound resource scopes. |
| Rust stable `Drop`, [destructor reference](https://doc.rust-lang.org/stable/reference/destructors.html) | Destructors are synchronous. They cannot await asynchronous close hooks. | Async cleanup needs an explicit async lifecycle API; relying on owner destruction alone cannot run async hooks to completion. | This is about stable Rust's destructor model. Experimental language features and future Rust releases may change available APIs. |
| Quarkus lifecycle guide, latest unversioned page accessed 2026-12-15, [graceful shutdown](https://quarkus.io/guides/lifecycle/#graceful-shutdown) | Quarkus can wait for active HTTP requests up to a configured shutdown timeout; graceful shutdown is disabled by default, and support is extension-specific. | Shutdown policy can be opt-in/configured and scoped to participating work rather than assumed to cover every subsystem. | Quarkus is an application framework with request-aware extensions; OxVert is a runtime library and cannot assume HTTP request semantics. |

## Options and trade-offs

### A. Runtime closes all root scopes

Runtime shutdown closes open root scopes, waits for their cleanup under a defined deadline, then stops reactors.

- Gives one lifecycle entry point and makes forgotten scopes visible to runtime shutdown.
- Couples runtime shutdown to user hooks and their latency.
- Requires a precise rule for roots whose contexts were dropped, repeated shutdown, and reactor failure.
- A caller timeout cannot forcibly interrupt a poll, destructor, or hook that does not yield.

### B. Applications close scopes explicitly

Applications close root scopes and inspect their outcomes before shutting down the runtime.

- Keeps runtime shutdown independent of application-level resource hooks.
- Makes lifecycle order visible in application code.
- A forgotten close leaves hooks unrun. Today context teardown already reports each skipped hook as `HookSkippedContextClosed` in the runtime's bounded report queue (`runtime_shutdown_reports_hooks_skipped_for_open_scopes`); the open question is whether that report is enough.

### C. Runtime offers opt-in managed roots

Applications choose which root scopes participate in runtime shutdown, with an explicit registration or builder policy.

- Allows a single shutdown path where wanted while preserving independent scopes.
- Adds configuration and ownership complexity; partial participation can surprise callers.
- Still requires a single deadline and failure-reporting contract.

## OxVert constraints

- RFC-0100's shutdown deadline currently bounds the caller's wait; `TimedOut` does not prove the reactor has stopped.
- RFC-0202 separates the scope cleanup deadline from each caller's wait deadline.
- Scope hooks run on their owning reactor and are observable through close outcomes.
- A reactor failure during scope cleanup returns `RuntimeError::Failed`; it does not fabricate a completed scope outcome.
- No option may claim a hard shutdown bound while a poll, callback, or destructor can fail to return.

See the linked RFCs for exact normative wording; this list is a discussion checklist.

## Tentative view

Option A is the simplest ownership story if the shutdown contract explicitly reuses one absolute deadline for root-scope cleanup and reactor stop, reports close failures, and distinguishes “caller stopped waiting” from “all reactors stopped.” Option B is simpler for a low-level runtime API. The current evidence does not settle whether implicit ownership is worth coupling every runtime shutdown to application hooks.

Context close already enumerates open scopes through the runtime's registry of weak scope references (`matching_scopes` in `crates/oxvert-core/src/schedule.rs`), so a scope is reachable while any strong reference to it is alive. Before recommending A, confirm that this covers roots whose context handles were dropped, and specify what happens when one reactor fails partway through the close sequence.

## Questions for discussion

1. Should the runtime close every open root scope, or should the caller close them explicitly?
2. If automatic closure is chosen, should shutdown's existing deadline be the cleanup deadline and the reactor-stop deadline?
3. Should participation be configurable per scope, globally on the builder, or not configurable?
4. What outcome should shutdown return when all reactors stop but one or more scope hooks fail?

## Promotion path

If discussion chooses automatic closure, revise the proposed amendment in RFC-0202 and the shutdown contract in RFC-0100 together. If discussion chooses explicit closure, revise RFC-0202 to remove its proposed runtime-shutdown behavior. In either case, use RFC-0000's review process; this RFD is not an acceptance record.

## References

- [RFC-0100: Multi-Reactor Runtime](../rfc/0100-multi-reactor-runtime.md)
- [RFC-0202: Resource Ownership](../rfc/0202-resource-ownership.md)
- [Vert.x 5.2.4 pin](../upstream/vertx-pin.md)
- [Vert.x 5.2.4 M0 contracts](../upstream/m0-contracts.md)
- [Vert.x 5.2.4 resource ownership](../upstream/m1-resource-ownership.md)
- [Tokio 1.54.1 runtime shutdown](https://docs.rs/tokio/1.54.1/tokio/runtime/struct.Runtime.html#shutdown)
- [Rust Reference: destructors](https://doc.rust-lang.org/stable/reference/destructors.html)
- [Quarkus application lifecycle and graceful shutdown](https://quarkus.io/guides/lifecycle/#graceful-shutdown) (unversioned page, accessed 2026-12-15)

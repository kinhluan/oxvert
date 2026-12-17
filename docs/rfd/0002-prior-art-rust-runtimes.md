# RFD-0002: Why not build OxVert on actix, ractor, glommio or plain Tokio?

**Status:** Discussion
**Author(s):** @kinhluan
**Created:** 2026-12-18
**Related:** RFC-0001, RFC-0003, RFC-0100, RFC-0101, RFC-0200, RFC-0201, RFC-0202, [Vert.x pin](../upstream/vertx-pin.md)

## Summary

Rust already has actor frameworks (actix, ractor), thread-per-core runtimes (glommio), and Tokio's own single-thread primitives (`LocalSet`, `LocalRuntime`). A reader of OxVert will reasonably ask why it does not build on one of them. This RFD records what each project does, read from a pinned source release, where OxVert overlaps, where it differs, and what OxVert could reuse or learn.

It is discussion material. It does not change any RFC and does not approve adopting or rejecting a dependency.

## Question

1. Does an existing Rust project already provide OxVert's model: reactors with context affinity, bounded admission, owned resource cleanup with deadlines, and Vert.x-style deployment and an addressed event bus?
2. If not, which parts should OxVert reuse as a dependency, copy as a design, or deliberately avoid?

Out of scope: performance comparisons (they need RFC-0600 measurements), networking stacks, and distributed clustering.

## Context

- OxVert runs each reactor on a dedicated thread as a Tokio current-thread runtime with a `LocalSet` (RFC-0100; `crates/oxvert-core/src/runtime.rs:273`). Tokio features are limited to `rt`, `sync` and `time` (RFC-0003 boundary check).
- A context stays on one reactor and may run `!Send` tasks (RFC-0101). Submissions take an admission permit; a full queue returns an error (RFC-0100).
- `ResourceScope` owns child scopes, tasks and async close hooks, with a cleanup deadline and an observable outcome (RFC-0202).
- Verticle and deployment are Draft (RFC-0200, RFC-0201); the event bus is M2 and not specified yet.

## Evidence and lessons

All crate sources were read from the crates.io release named in each row. Line numbers refer to that release.

### Tokio 1.54.1 (`LocalSet`, `LocalRuntime`)

| Observed fact | Possible lesson for OxVert | Limits |
|---|---|---|
| `LocalSet::spawn_local` runs `!Send` futures on the thread that drives the set (`src/task/local.rs:394`, `:591`). OxVert uses it today. | Already the foundation of OxVert's reactor. | It is an executor primitive: no admission limit, no context identity, no cleanup ownership. |
| `LocalRuntime` is public and not behind `tokio_unstable`: "capable of driving tasks which are not `Send + Sync` without the use of a `LocalSet`", "internally identical to `current_thread`", built with `Builder::build_local` (`src/runtime/local_runtime/runtime.rs:14-32`, `src/runtime/builder.rs:1186`). It "is incompatible with `LocalSet`". | A candidate to replace current-thread runtime + `LocalSet` inside each reactor, removing one layer. Worth a measured spike, not a switch on reading alone. | Switching would touch the RFC-0100 shutdown and drop order (`runtime.rs:268`) and the Loom-checked lifecycle; the gain is unmeasured. |

### actix-rt 2.16.0, actix 0.13.6, actix-server 2.10.1

| Observed fact | Possible lesson for OxVert | Limits |
|---|---|---|
| An `Arbiter` is a named thread that runs a Tokio current-thread runtime with a `LocalSet` (actix-rt `src/runtime.rs:17-26`, `src/arbiter.rs:363-390`) and spawns received futures with `spawn_local` (`src/arbiter.rs:282`). | **Same reactor shape as OxVert.** The "why not actix" question is fair at this layer. | — |
| `Arbiter::spawn` and `spawn_fn` require `Send + 'static` (`src/arbiter.rs:53-55`, `:68-70`); the command channel is `mpsc::unbounded_channel` (`src/arbiter.rs:363`). | OxVert differs: submissions are bounded by admission permits (RFC-0100), and `!Send` work is created on the reactor through a context. | actix limits load at higher layers (mailboxes, server back-pressure), not at the arbiter. |
| `Actor: Sized + Unpin + 'static`, no `Send` (actix `src/actor.rs:75`). Lifecycle hooks `started`, `stopping`, `stopped` are synchronous `fn`s (`:80`, `:92`, `:101`); after `stopped` "the actor will be dropped". | An actor is close to a Verticle instance, but its stop cannot await async cleanup and has no deadline. RFC-0201's bounded async `stop` and RFC-0202's close hooks fill that gap. | Async work can be spawned from `stopping` by returning `Running::Continue`; that is a pattern, not a deadline contract. |
| Mailbox `DEFAULT_CAPACITY` is 16 (`src/mailbox.rs:11`), but `do_send` "is always queued, even if the mailbox for the receiver is full. If the mailbox is closed, the message is silently dropped" (`src/address/mod.rs:95-100`). | A lesson for the M2 event bus: every send path should respect the bound, and dropped messages should be reported, as RFC-0100 already requires for submissions. | `try_send` and `send` do respect the bound. |
| `SystemService` and `ArbiterService` give one named actor per system or per arbiter (`src/registry.rs:102`, `:254`). | Closest actix concept to an event-bus address, but it is a typed singleton registry, not address-based pub/sub or request/reply. | — |
| Neither actix nor actix-rt calls `catch_unwind`; panic handling is left to Tokio's task layer. | OxVert's explicit panic reports (RFC-0100) are a real difference. | Behavior after a handler panic was not traced in this RFD. |
| actix-server starts one worker per `available_parallelism()` by default, each on its own current-thread runtime (`src/builder.rs:64`, `src/worker.rs:288`, `:376`, `:437`). | Confirms the thread-per-core server pattern OxVert targets for later networking. | Specific to the HTTP server. |

### ractor 0.16.6

| Observed fact | Possible lesson for OxVert | Limits |
|---|---|---|
| `Actor: Sized + Sync + Send + 'static`, `State: Any + Send + 'static`, `Message: Any + Send` (`src/actor.rs:125`, `src/lib.rs:276`, `src/message.rs:95`). Actors run as Tokio tasks (default feature `tokio_runtime`). | ractor targets work-stealing, `Send` actors. OxVert targets thread affinity and `!Send` state, so it cannot adopt ractor's core actor type. | — |
| A separate `thread_local` module supports `!Send` actors through `ThreadLocalActorSpawner`, and "ONLY works currently with Tokio's `rt` feature, specifically due to the usage of `tokio::task::LocalSet`" (`src/thread_local.rs:6-9`, `:107`). | Independent confirmation that `!Send` actors in Rust end up on `LocalSet`, as OxVert does. | It is an add-on path, not the default model. |
| Lifecycle hooks `pre_start`, `post_start`, `post_stop` are `async` (`src/actor.rs:170`, `:206`, `:241`); `stop_and_wait`, `kill_and_wait`, `drain_and_wait` and `stop_children_and_wait` take an optional timeout (`src/actor/actor_cell.rs:432-611`). | Closest prior art to RFC-0201's async start/stop with a deadline. Compare its semantics in detail when RFC-0201 is reviewed. | Timeout semantics (what happens to the hook after timeout) were not traced here. |
| Supervision: panics in the actor loop are caught (`src/actor.rs:905`, `:1135`) and reported to the supervisor (`handle_supervisor_evt`, `:350`). | Matches OxVert's "failures are reported, not lost". A model for deployment failure reports to the parent (RFC-0201). | — |
| Mailboxes are unbounded: `mpsc_unbounded()` for messages and supervision (`src/actor/actor_properties.rs:114-115`). | Differs from OxVert's bounded admission. | — |
| Process groups (`pg`) are named groups of actors that support dispatch to one member, broadcast, and partial broadcast, "inspired from Erlang's `pg` module" (`src/pg.rs:1-19`). | **The closest Rust prior art to a Vert.x event-bus address** (send = one consumer, publish = all). Study it before writing the M2 event-bus RFC. | Groups hold typed actor cells, not codec-based messages to handler closures. |

### glommio 0.9.0

| Observed fact | Possible lesson for OxVert | Limits |
|---|---|---|
| "Asynchronous thread per core applications", based on `io_uring`, "Linux-only, with a kernel version 5.8 or newer recommended" (`src/lib.rs:1-15`). Executors can be pinned to CPUs with `Placement::Fixed` (`src/lib.rs:53`). | Strongest thread-per-core design, but adopting it would drop macOS and Windows and the Tokio ecosystem, which RFC-0003 depends on. | OxVert is portable and Tokio-based by decision. |
| `spawn_local` accepts `Future + 'static` without `Send` (`src/executor/mod.rs:1928`, `:2602`). Cross-thread communication uses explicit channels: `shared_channel`, `channel_mesh`, `sharding` (`src/channels/`). | Same affinity model as OxVert contexts. `channel_mesh` and `sharding` are prior art for routing messages between reactors in the M2 event bus. | — |
| Task queues have scheduler `Shares` and a `Latency` class; tasks are cooperative and should call `yield_if_needed()` (`src/lib.rs`, task-queue section; `Latency::Matters` at `:489`). | Prior art for M3 scheduling (priorities, fairness, blocked-reactor detection). | OxVert has no task queues yet. |
| The latest crates.io release, 0.9.0, was published on 2024-03-25. | A maintenance risk for any dependency on it. | Repository activity after that date was not checked. |

### Other projects not reviewed in detail

kameo (actor framework on Tokio), monoio (ByteDance, thread-per-core, io_uring), compio (completion-based, cross-platform) and ntex (actix fork) belong to the same families. A follow-up can add rows if a decision depends on them.

## Options and trade-offs

### A. Build on actix (actix-rt arbiters, actix actors as verticles)

- Reuses a mature reactor layer and a large user base.
- Inherits unbounded arbiter queues, a `do_send` that ignores capacity, synchronous stop hooks, and no panic reports. Each conflicts with an accepted OxVert RFC (RFC-0100 admission and panic isolation, RFC-0202 async cleanup).
- Deployment, an addressed event bus and owned resource cleanup would still be written on top.

### B. Build on ractor

- Async lifecycle, supervision, timeouts and process groups are close to RFC-0201 and the future event bus.
- The core actor is `Send + Sync` on a work-stealing runtime, which conflicts with RFC-0101 context affinity; the `!Send` path is secondary.
- Unbounded mailboxes conflict with RFC-0100.

### C. Build on glommio

- Best thread-per-core and I/O story.
- Linux-only, outside the Tokio ecosystem, and its last release is from 2024.

### D. Keep OxVert's own layer on Tokio (current direction) and borrow designs

- Keeps the accepted contracts: affinity, bounded admission, panic reports, owned cleanup with deadlines, portable Tokio base.
- Costs implementation and maintenance of a layer that overlaps actix-rt.
- Borrow, do not depend: `LocalRuntime` (spike), ractor `pg` and supervision (M1 and M2 design input), glommio channel mesh and task queues (M2 and M3 design input), actix `do_send` as a counter-example.

## OxVert constraints

- RFC-0100: bounded admission; panics are caught and reported; shutdown with deadlines.
- RFC-0101: a context stays on one reactor and may run `!Send` work.
- RFC-0202: async close hooks with a cleanup deadline and an observable outcome.
- RFC-0003: Tokio limited to `rt`, `sync` and `time`; crate boundaries checked in CI.
- RFC-0002: OxVert follows Vert.x semantics where stated, not API compatibility.

## Tentative view

Option D. No reviewed project provides affinity, bounded admission, owned async cleanup and Vert.x deployment together. actix is closest at the reactor layer, and ractor is closest in lifecycle and addressing. The short answer to "why not actix?": actix-rt has the same reactor shape, but its arbiter queue is unbounded, `do_send` ignores capacity, and its actors stop synchronously without a deadline. Those are the properties OxVert's accepted RFCs exist to guarantee.

This view would change if a measured spike showed that wrapping actix-rt or ractor's thread-local actors could meet RFC-0100 and RFC-0202 with less code than OxVert's own layer.

## Questions for discussion

- Should OxVert spike `tokio::runtime::LocalRuntime` in place of current-thread runtime + `LocalSet`, and measure it with RFC-0600?
- Should the M2 event-bus RFC take ractor `pg` (dispatch, broadcast, membership monitoring) as its main prior-art comparison next to Vert.x?
- Should RFC-0201 review compare its stop deadline with ractor's `stop_and_wait(timeout)` semantics in detail?
- Should the README FAQ carry the short "why not actix?" answer?

## Promotion path

No direct RFC change. Findings feed the M2 event-bus RFC, RFC-0201 review and any RFC-0100 amendment that changes the reactor runtime type.

## References

- Tokio 1.54.1: https://docs.rs/tokio/1.54.1/tokio/runtime/struct.LocalRuntime.html, https://docs.rs/tokio/1.54.1/tokio/task/struct.LocalSet.html
- actix-rt 2.16.0: https://docs.rs/actix-rt/2.16.0/actix_rt/struct.Arbiter.html
- actix 0.13.6: https://docs.rs/actix/0.13.6/actix/trait.Actor.html
- actix-server 2.10.1: https://docs.rs/actix-server/2.10.1/actix_server/
- ractor 0.16.6: https://docs.rs/ractor/0.16.6/ractor/, https://docs.rs/ractor/0.16.6/ractor/pg/index.html
- glommio 0.9.0: https://docs.rs/glommio/0.9.0/glommio/

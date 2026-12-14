# RFC-0202 — Resource Ownership

- Status: Draft
- Authors: Claude (agent), for `kinhluan`
- Created: 2026-12-14
- Updated: 2026-12-14
- Depends on: 0003, 0100, 0101
- Tracking issue:
- Upstream reference (tag/commit/path): Vert.x `5.2.4`, `52484be1a68f5edf858809e093ef98453af434e5`, `vertx-core/src/main/java/io/vertx/core/internal/CloseFuture.java` and `CloseSequence.java`. Evidence: [m1-resource-ownership.md](../upstream/m1-resource-ownership.md).

## Summary

This RFC proposes `ResourceScope`, the owner of everything an application unit starts: tasks, child scopes, and asynchronous close hooks.

- A scope belongs to one context, and its cleanup runs on that context's reactor.
- Closing a scope does four things in a fixed order:
  1. stop new registrations;
  2. close child scopes;
  3. cancel owned tasks;
  4. run close hooks in reverse registration order.
- Close runs under one deadline. It reports every hook failure and panic, and returns an outcome shaped like `ShutdownOutcome`.
- RFC-0200 (Verticle) and RFC-0201 (Deployment) will build undeploy on top of this. This RFC does not define verticles.

## Motivation

`Context::close` stops admission and cleans context-local state. It does not cancel tasks that are already running. It does not run asynchronous cleanup. It does not say what a context's owned work is.

The concept (section 3.5, "Resource lifecycle") asks for four things:

- tracking of consumers, timers, child tasks and sockets;
- undeploy that stops admission, cancels or drains work, closes resources and reports failures;
- defined order, deadlines and idempotency;
- an answer for orphan tasks.

It also notes that Rust `Drop` cannot run asynchronous cleanup.

The roadmap requires cleanup to be designed before messaging (M2): "not retrofitted at M4". Every later resource type registers with a scope: an event bus consumer, a timer, a worker job, a socket. If the scope contract is wrong, each of those resource types inherits the error.

## Goals and non-goals

Goals:

- One owner per resource, and a tree of scopes.
- Registration is refused after close starts.
- Close has a deterministic order, one deadline, is idempotent, and reports failures.
- Task cancellation is defined in terms of Rust futures.
- A dropped scope handle has defined behavior.
- The number of entries a scope tracks is bounded.

Non-goals:

- Verticle and deployment state machines. They belong to RFC-0200 and RFC-0201.
- Drain policies, meaning waiting for in-flight work to finish on its own. See Unresolved questions.
- Per-operation deadlines and cancellation tokens passed into user code. That is RFC-0107.
- Timers, workers, sockets and event bus consumers themselves. This RFC only defines how they will register.
- Supervision and restart (RFC-0204).

## Upstream behavior and compatibility

Vert.x tracks ownership with `CloseFuture`. Its observed behavior is recorded in [m1-resource-ownership.md](../upstream/m1-resource-ownership.md).

| Aspect | Vert.x 5.2.4 | This proposal | Reason |
|---|---|---|---|
| Registration after close | `add` returns `false` | Returns `RuntimeError::Closed` | Same semantics, Rust error type |
| One owner per child | `IllegalStateException` on a second owner | Enforced by construction: a child is created *from* its parent | No runtime check needed |
| Repeated close | Returns the same future | Returns the same outcome | Same |
| Order of sibling hooks | Concurrent, `HashMap` order | Sequential, reverse registration order | Deterministic, mirrors Rust drop order, and makes dependent resources safe |
| Hook failure | Swallowed; the owner completes successfully | Recorded in the outcome | RFC-0001: failures are observable |
| Deadline | None | One deadline per close | RFC-0100 shutdown style |
| Cancel running work | Up to each resource | Owned tasks are cancelled by drop | Rust futures support this directly |
| Order between parent and children | Deployment closes children first | Scope closes children first | Same |

Code written for Vert.x is not a compatibility target (RFC-0002). The table records divergence on purpose.

## Proposed design

### Structure

A `ResourceScope` is a node in a tree.

- A **root scope** is created by the runtime, together with a new context. The scope is bound to that context.
- A **child scope** is created from a parent and is bound to the parent's context.
- A scope never moves to another context.

A scope owns three kinds of entries:

- **Tasks** started through the scope. Each is a future spawned on the scope's context.
- **Child scopes.**
- **Close hooks.** Each hook is an asynchronous closure that runs once when the scope closes.

A task that finishes on its own removes its entry. A child scope that closes removes its entry from the parent. A long-lived scope therefore does not grow with completed work.

### States

```text
Open ──close()──▶ Closing ──all steps done──▶ Closed
                     │
                     └──deadline reached──▶ Closed (TimedOut)
```

The state changes from `Open` to `Closing` exactly once. That change and admission share one linearization point, as in RFC-0101's lifecycle word. A registration that succeeds before the change is owned by the scope and is cleaned up. A registration that comes after the change fails with `Closed`.

### Close sequence

`close(deadline)` runs these steps on the scope's context:

1. **Stop admission.** The scope moves to `Closing`. New tasks, hooks and child scopes are refused.
2. **Close children.** Child scopes close in reverse creation order. Each one runs this same sequence, and the deadline of the outer close applies to them.
3. **Cancel tasks.** Every owned task that has not finished is cancelled. In Rust, cancelling a future means dropping it. The task's future is dropped on the reactor thread, between polls, with the scope's context current. A destructor that panics is caught and recorded.
4. **Run hooks.** Close hooks run one at a time, in reverse registration order, each awaited before the next starts. A hook that returns an error or panics is recorded, and the next hook still runs.
5. **Finish.** The scope moves to `Closed`, detaches from its parent, and publishes its outcome.

Children close before the parent's own tasks and hooks. A parent's hook may therefore rely on its children being closed. That matches the Vert.x order for deployments, where children are undeployed first.

Tasks are cancelled before hooks run. A hook may therefore release a resource that a task was using, without the task touching it again.

### Deadline

One deadline covers the whole close, children included. If the deadline passes before step 5:

- every step that has not started is skipped;
- a hook that is still running is dropped, which cancels it;
- the outcome is `TimedOut`, with a count of skipped hooks and of tasks that could not be dropped.

A non-returning poll or destructor cannot be interrupted, as RFC-0100 already states for reactors. The deadline still returns control to the caller, and the scope stays in `Closing` until that code returns.

### Outcome

```rust
pub enum CloseOutcome {
    /// Every step completed and nothing failed.
    Closed,
    /// Every step completed; at least one hook failed or one destructor panicked.
    ClosedWithFailures(Vec<CloseFailure>),
    /// The deadline passed first. Failures seen before that point are kept.
    TimedOut { failures: Vec<CloseFailure>, skipped_hooks: usize },
}
```

Each `CloseFailure` names the scope id, the step (child, task, or hook), the hook's registration index, and either the error text or the panic message. A repeated `close` returns the outcome of the first close, and does not run any step twice.

### Dropping a scope handle

Rust cannot await inside `Drop`. Neither of the two plain options is acceptable:

- **Leak:** keeping tasks and hooks alive with no owner.
- **Synchronous drop:** dropping hooks without running them.

When the last handle of an open scope is dropped, the scope instead schedules its own close on its context, with no deadline. The outcome of that implicit close goes into the runtime's report queue (the bounded queue from RFC-0101), marked as implicit. Vert.x's `CloseFuture` describes the same idea: a close future can be closed "when the future is unreachable".

An application that needs a deadline or the outcome calls `close` explicitly.

### Relation to context close

A scope uses its context to run cleanup. If the context is closed while a scope on it is still `Open`:

- tasks of that scope are dropped during the context's own teardown;
- hooks of that scope do not run;
- each skipped hook is recorded in the runtime's report queue.

This is a programming error that is reported, not silently tolerated. RFC-0201 is expected to close a deployment's root scope before its context. A close that has already started (the scope is `Closing`) is not cut short when the context closes: its cleanup units are already admitted, and RFC-0101 lets admitted units finish.

### Bounds

A scope tracks at most `scope_capacity` live entries: tasks plus hooks plus child scopes. The proposed default is 4096, configurable on `Builder`. A registration beyond that returns `RuntimeError::AdmissionFull`, the same error the reactor queue uses. The limit prevents a scope that keeps registering hooks without closing from growing without bound. Completed tasks and closed children free their entries.

## Public API and examples

A sketch only. Names and bounds are decided at implementation review.

```rust
let runtime = Builder::new().build()?;
let scope = runtime.create_scope()?;          // new context plus root scope

let child = scope.child()?;                   // same context
scope.spawn(async { serve().await })?;        // owned task, cancelled on close
scope.on_close(|| async {                     // runs once on close, in LIFO order
    flush_buffers().await?;
    Ok(())
})?;

// From any thread: close and wait, bounded by a deadline.
let outcome = scope.close_blocking(Duration::from_secs(5))?;
assert_eq!(outcome, CloseOutcome::Closed);
```

- `ResourceScope` is `!Send`, like `Context`. `ResourceScope::send()` returns a `Send` handle that can register `Send` tasks and close the scope from another thread.
- `close` is asynchronous and returns a future that completes on the caller's executor once the outcome is known. `close_blocking` blocks a thread that is not a reactor. On a reactor thread it returns `RuntimeError::OnReactor`, as `shutdown` does.
- Hook closures return `Result<(), Box<dyn Error + Send + Sync>>` inside a future.

## Normative semantics and invariants

These apply once the RFC is accepted.

- A scope is bound to exactly one context for its whole life. All of its cleanup runs on that context's reactor, with that context current.
- Every entry has exactly one owner scope. A child scope is created from its parent and cannot be moved.
- The change from `Open` to `Closing` happens once, and is the single linearization point between registration and close. A registration either happens before it and is cleaned up, or fails with `Closed`.
- Close order is: stop admission, then close children (reverse creation order), then cancel tasks, then run hooks (reverse registration order, one at a time).
- A failed or panicking hook does not stop later hooks. Every failure is in the outcome.
- One deadline bounds the whole close, including children. Passing it yields `TimedOut` and cancels the hook that is running.
- `close` is idempotent and returns the first outcome.
- Dropping the last handle of an open scope schedules an implicit close with no deadline. Its outcome is reported to the runtime's report queue.
- Hooks of a scope that is still `Open` when its context closes do not run, and each one is reported.
- A scope's live entries never exceed `scope_capacity`. A registration beyond it fails with `AdmissionFull`.

## Concurrency, ownership and failure modes

- **Registration racing close.** Both registration and close go through one atomic state, so there is no window in which a registration is accepted but never cleaned up. A Loom model of this race, like the RFC-0101 lifecycle model, is a conformance requirement.
- **A close from another thread.** The `Send` handle submits the close as a unit on the scope's context. All entry bookkeeping stays on the reactor thread, so no lock is held across an await.
- **A hook that registers with its own scope.** It gets `Closed`, because the scope is already `Closing`.
- **A hook that closes its own scope.** It gets the pending outcome future. Awaiting that future inside the hook would deadlock the close, so the call returns `RuntimeError::WrongContext` instead. The exact error kind is decided at implementation.
- **A task that is polling when cancellation starts.** Cancellation drops it after the current poll returns. A poll that never returns blocks the reactor, as today.
- **A panic in a task destructor or a hook.** It is caught, recorded in the outcome, and the sequence continues.
- **Reactor failure during close.** The outcome is `TimedOut` once the deadline passes. The runtime reports the reactor as failed, as RFC-0100 specifies.

## Resource limits and shutdown

- The per-scope `scope_capacity` bounds tracked entries, with a proposed default of 4096.
- Runtime shutdown (RFC-0100) is unchanged by this RFC. A scope that is still open at shutdown is handled by the context-close rule above: its tasks are dropped and its skipped hooks are reported. A later RFC may make shutdown close root scopes first.
- Close holds no lock across an await, and keeps its bookkeeping on the reactor thread.

## Compile-time and runtime impact

- No new dependency. The code lives in `oxvert-core`, as RFC-0003 assigns `resource` to that crate.
- Each owned task carries one extra entry in a scope-local table. Cancellation uses the abort handle that Tokio's `spawn_local` already returns.
- A hook is a boxed closure and a boxed future, allocated only when it is registered.
- The scope table is touched only on the reactor thread, so the M0 dispatch path gains no atomic operation.

## Security and observability

- Every close has an outcome. Implicit closes and skipped hooks go to the runtime's bounded report queue, which counts overflow.
- Failure text is application-provided. It is not logged by the runtime.
- A scope id is reported with each failure, so a failure can be traced to its owner.

## Alternatives and trade-offs

- **Concurrent hooks, as in Vert.x.** Faster when hooks are independent, but the order is undefined and dependent resources race. Rejected as the default. A hook that wants concurrency can join several futures itself.
- **Swallow hook failures, as in Vert.x.** Simpler, but it hides leaks. Rejected under RFC-0001.
- **Make `Context::close` close its scopes.** That would turn context close into an asynchronous operation and change an Accepted API. Deferred to RFC-0201, which owns the deployment order.
- **A synchronous `Drop` that runs hooks without awaiting.** Impossible for asynchronous hooks. Dropping them without running them silently skips cleanup. Rejected.
- **Drain instead of cancel.** Waiting for tasks to finish on their own is gentler, but needs a signal to tasks, which is RFC-0107 territory. Cancel is the M1 default. Drain is an unresolved question.
- **Structured concurrency only (no detached scope handles).** Every task would be awaited by its parent. That is safer, but it does not fit deploy and undeploy, where the owner outlives the call that started the work.

## Conformance tests and benchmarks

Required before this RFC can move to Implemented:

- Registration racing close: a Loom model in which exactly one of "registered and cleaned up" or "refused with `Closed`" happens.
- Close order: children, then tasks, then hooks in reverse order. A test records the order observed.
- A failing hook and a panicking hook are both in `ClosedWithFailures`, and later hooks still run.
- Deadline: a hook that never completes yields `TimedOut` with the right skipped count. A later explicit close returns the same outcome.
- Idempotency: two concurrent closes give one sequence and the same outcome.
- Drop of the last handle runs an implicit close, whose report is in the queue.
- Context closed under an open scope: hooks are skipped and reported.
- Capacity: registration `scope_capacity + 1` fails with `AdmissionFull`, and completed tasks free their entries.
- Cancellation runs task destructors with the scope's context current.

Benchmark (RFC-0600, a separate workload): close latency of a scope with N tasks and N hooks, and the per-entry memory cost. Neither is a gate.

## Migration / compatibility

The change is additive. `Context`, `Runtime` and their outcomes are unchanged. Existing code that does not use scopes behaves as before.

## Unresolved questions

- **Drain.** Should close offer a drain phase, in which tasks get a signal and a grace period before cancellation? This depends on RFC-0107.
- **Default `scope_capacity`.** Is 4096 the right default, or should it be derived from the reactor queue capacity?
- **Ordering across contexts.** A child scope on a different context than its parent would allow a deployment to span reactors. It is excluded here, because cleanup would have to cross reactors. Is that acceptable for M1?
- **Runtime shutdown.** Should shutdown close root scopes before stopping reactors? Doing so would make shutdown wait on application hooks.
- **Hook error type.** Is `Box<dyn Error + Send + Sync>` acceptable, or should hooks return a dedicated error type?

## Review record

None yet.

## References

- [m1-resource-ownership.md](../upstream/m1-resource-ownership.md)
- [m0-contracts.md](../upstream/m0-contracts.md), deployment lifecycle and cleanup
- [oxvert-concept.md](../oxvert-concept.md), section 3.5
- RFC-0003, RFC-0100, RFC-0101
- RFC-0107, reserved for cancellation and deadlines
- RFC-0200 and RFC-0201, reserved for verticles and deployment

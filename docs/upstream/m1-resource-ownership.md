# Vert.x 5.2.4 behavior relevant to resource ownership

Evidence from commit `52484be1a68f5edf858809e093ef98453af434e5` (tag `5.2.4`). Paths are relative to `vertx-core/src/main/java/io/vertx/core/`. Line numbers name the place the observation was read. This note does not choose OxVert behavior. Deployment ordering is recorded in [m0-contracts.md](m0-contracts.md#deployment-lifecycle).

## Closeable

`Closeable` has one method, `close(Completable<Void> completion)`. The resource must notify `completion` when its close has completed (`Closeable.java:21-29`). Close is asynchronous by contract. The interface has no deadline and no failure policy.

## CloseFuture

`internal/CloseFuture.java` is the owner of a set of closeables.

- **Admission after close.** `add` returns `false` once the future is closed, instead of registering the closeable (`CloseFuture.java:54-57`).
- **Single owner.** A nested closeable (another `CloseFuture` or a `CloseSequence`) records its owner. Adding it to a second owner throws `IllegalStateException` (`CloseFuture.java:58-66`).
- **Idempotent close.** `close` sets `closed` under the lock. A second call returns the same future without running the hooks again (`CloseFuture.java:115-124`).
- **Children close concurrently.** `cascadeClose` copies the children out of a `HashMap`, clears the map, and calls every hook's `close` in that copy's iteration order. It does not wait for one hook before calling the next (`CloseFuture.java:126-161`). The order is not specified, because it comes from a `HashMap`.
- **Failures do not fail the owner.** Each hook's promise increments a shared counter on *any* completion, success or failure. When the counter reaches the number of hooks, the owner's promise completes successfully (`CloseFuture.java:146-152`). A hook that throws is logged when a logger exists and its promise is failed (`CloseFuture.java:153-160`). That failure is not propagated to the owner's future.
- **No deadline.** The owner's future completes only when every hook has completed. Nothing here bounds the wait.
- **Detach after close.** A nested future removes itself from its own owner once its hooks are done (`CloseFuture.java:163-176`). The class comment says a close future may also be closed "when the future is unreachable" (`CloseFuture.java:23-26`). The code read here does not show that unreachability path.

## CloseSequence

`internal/CloseSequence.java` runs a fixed list of close steps in order.

- Steps are indexed from the last to the first. `close` is `progressTo(0)` (`CloseSequence.java:38-50`, `126-128`).
- One step runs at a time. The next step starts in the completion callback of the previous one (`CloseSequence.java:82-111`).
- The callback ignores whether the step failed. A failed step still advances the sequence (`CloseSequence.java:89-107`).
- `progressTo(step)` lets the owner stop part way and resume later (`CloseSequence.java:63-80`).

## Non-findings

- No cancellation of running work appears in these types. A close hook is a callback; what it cancels is up to the resource.
- No limit on the number of children in one `CloseFuture` was found.
- No ordering between sibling resources is guaranteed by `CloseFuture`. Ordered teardown needs a `CloseSequence` or deployment logic.
- The 4.5.37 tree was not checked out. Behavior above is 5.2.4 only.

## Open decisions

| Concept decision | Upstream evidence | OxVert decision |
|---|---|---|
| Registration after close | `add` returns false | RFC-0202 (proposed: error) |
| Sibling close order | Concurrent, unspecified | RFC-0202 (proposed: reverse registration order) |
| Hook failure | Swallowed; owner succeeds | RFC-0202 (proposed: reported in the outcome) |
| Deadline | None | RFC-0202 (proposed: a cleanup deadline set by the first close, separate from each caller's wait) |
| Unreachable owner | Mentioned in the class comment, path not traced | RFC-0202 (proposed: implicit close plus report) |

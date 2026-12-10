# Vert.x pin

- Verified on: 2026-12-10
- Primary tag: 5.2.4
- Primary commit: 52484be1a68f5edf858809e093ef98453af434e5
- Annotated tag object: 65ee53c9372480395e9837bacae175b3143bc87f
- Secondary tag: 4.5.37
- Secondary commit: 64a450f67965c10040913595a75627784f1c926b
- Upstream license identifier seen in-tree: EPL-2.0 OR Apache-2.0
- Command: `git ls-remote --tags https://github.com/eclipse-vertx/vert.x.git 'refs/tags/5.2.4' 'refs/tags/5.2.4^{}' 'refs/tags/4.5.*'`

`LICENSE.md` at the primary commit states that the program is available under the Eclipse Public License 2.0 or the Apache Software License 2.0. Java sources carry `SPDX-License-Identifier: EPL-2.0 OR Apache-2.0`. This note records that identifier. It is not a license review.

The primary commit is the peeled tag `5.2.4^{}`, confirmed by a depth-1 clone whose `HEAD` is `52484be1a68f5edf858809e093ef98453af434e5`. The secondary commit is the peeled tag `4.5.37^{}`, the highest `4.5.*` patch returned by the command above. The 4.5 tree was not checked out for this note.

## Paths at the primary commit

Paths are relative to the repository root at commit `52484be1a68f5edf858809e093ef98453af434e5`.

| Contract | Path | Note |
|---|---|---|
| Vertx | `vertx-core/src/main/java/io/vertx/core/Vertx.java` | found |
| Context | `vertx-core/src/main/java/io/vertx/core/Context.java` | found |
| Context internal type actually present | `vertx-core/src/main/java/io/vertx/core/internal/ContextInternal.java` | found. `EventLoopContext.java` is absent; closest names are `io.vertx.core.impl.ContextImpl` and `io.vertx.core.impl.EventLoopExecutor` |
| Verticle | `vertx-core/src/main/java/io/vertx/core/Verticle.java` | found |
| Deployment | `vertx-core/src/main/java/io/vertx/core/DeploymentOptions.java` | found. Internal type `io.vertx.core.internal.deployment.Deployment` also found |
| EventBus | `vertx-core/src/main/java/io/vertx/core/eventbus/EventBus.java` | found |
| MessageConsumer | `vertx-core/src/main/java/io/vertx/core/eventbus/MessageConsumer.java` | found |
| Worker execution | `vertx-core/src/main/java/io/vertx/core/WorkerExecutor.java` | found. Implementation type `io.vertx.core.impl.WorkerExecutorImpl` also found |
| Resource cleanup | `vertx-core/src/main/java/io/vertx/core/Closeable.java` | found. Internal close types `io.vertx.core.internal.CloseFuture` and `io.vertx.core.internal.CloseSequence` also found |

No method bodies are copied here.

# Vert.x 5.2.4 behavior relevant to M0

Evidence from commit `52484be1a68f5edf858809e093ef98453af434e5` (tag `5.2.4`). Paths are relative to that repository. Line numbers name the place the observation was read. This note does not choose OxVert behavior.

## Execution model

`ThreadingModel` says event-loop tasks are scheduled on the event-loop thread, worker tasks on a platform-thread worker pool, and virtual-thread tasks on a virtual thread (`vertx-core/src/main/java/io/vertx/core/ThreadingModel.java:22-33`).

`ContextImpl` stores its `EventLoopExecutor` in a `final` field set by the constructor (`vertx-core/src/main/java/io/vertx/core/impl/ContextImpl.java:45`, `54-66`). `EventLoopExecutor` holds one Netty `EventLoop` and runs commands with `eventLoop.execute` (`vertx-core/src/main/java/io/vertx/core/impl/EventLoopExecutor.java:23-40`).

`VertxImpl.createContext` builds that pair from the `EventLoop` argument (`vertx-core/src/main/java/io/vertx/core/impl/VertxImpl.java:587-615`). `getOrCreateContext` calls `createContext(Thread)` when the thread has no current context (`VertxImpl.java:471-476`). That method (`VertxImpl.java:492-534`) does the assignment:

- A Vert.x worker thread gets `ThreadingModel.WORKER` and `eventLoopGroup.next()` (`VertxImpl.java:494-495`).
- A Vert.x event-loop thread gets `ThreadingModel.EVENT_LOOP` and the current executor (`VertxImpl.java:497-498`).
- Any other thread takes `stickyEventLoop()`, which caches an event loop chosen with `eventLoopGroup.next()` under the current thread id (`VertxImpl.java:501-502`, `537-551`). If an event-executor provider returns an executor for that thread, the context is `ThreadingModel.EXTERNAL` (`vertx-core/src/main/java/io/vertx/core/ThreadingModel.java:35-39`, `VertxImpl.java:505-529`). Otherwise it is `ThreadingModel.EVENT_LOOP` on the sticky loop (`VertxImpl.java:531`).

A private overload in the same file calls `nettyEventLoopGroup().next()` and has no caller in `VertxImpl.java`. A duplicate context delegates `executor()` and `nettyEventLoop()` to the wrapped context (`vertx-core/src/main/java/io/vertx/core/impl/DuplicatedContext.java:83-94`).

## Context ordering

`Context.runOnContext` is documented as running the action asynchronously on the same context, some time after the current execution has completed (`vertx-core/src/main/java/io/vertx/core/Context.java:101-105`). `ContextInternal.runOnContext` implements that by `executor().execute` (`vertx-core/src/main/java/io/vertx/core/internal/ContextInternal.java:50-51`).

`ContextBase.execute` runs the task inline when `executor().inThread()` is already true, and otherwise schedules it (`vertx-core/src/main/java/io/vertx/core/impl/ContextBase.java:94-98`). `emit` follows the same split and reports exceptions from the inline call (`ContextBase.java:78-90`).

No Rust-style await point appears in these types. A second task on the same event loop is a separately scheduled `Runnable`. Re-entry is possible when code calls `execute` while already on the context executor, because that path runs inline.

## Context-local state

Each `ContextBase` has its own `Object[] locals` (`vertx-core/src/main/java/io/vertx/core/impl/ContextBase.java:27-30`). `getLocal` and `putLocal` index that array (`ContextBase.java:43-69`). `ContextImpl.duplicate` constructs a `DuplicatedContext` with a new array (`ContextImpl.java:202-203`). `ContextImpl.contextData` lazily creates a `ConcurrentHashMap` on that context instance (`ContextImpl.java:170-175`).

## Blocking

`Context.executeBlocking` documents execution on a worker-pool thread and completion of the returned future on the original context (`Context.java:108-132`). The default overload requests ordered execution (`Context.java:141-142`).

`ContextImpl.executeBlocking` passes the context's `executeBlockingTasks` queue when `ordered` is true and passes `null` otherwise (`ContextImpl.java:127-128`). `ExecuteBlocking.executeBlocking` runs the callable inside `WorkerTask.execute` on `workerPool.executor()`, or through `TaskQueue.execute` when a queue is present (`vertx-core/src/main/java/io/vertx/core/impl/ExecuteBlocking.java:25-58`). A rejected pool fails the promise with `RejectedExecutionException` (`ExecuteBlocking.java:46-63`).

`FutureImpl.completeInternal` publishes the result under the future's own lock, then calls `emitResult` outside that lock (`vertx-core/src/main/java/io/vertx/core/impl/future/FutureImpl.java:126-138`). `FutureBase.emitResult` schedules `context.execute` when the caller is not already running on the context (`vertx-core/src/main/java/io/vertx/core/impl/future/FutureBase.java:81-83`). For an event-loop context, that schedule is `EventLoop.execute` (`EventLoopExecutor.java:39-40`).

## Deployment lifecycle

The public verticle hooks are `init`, `start(Promise<Void>)`, and `stop(Promise<Void>)` (`vertx-core/src/main/java/io/vertx/core/Verticle.java:49-73`). This tree has no public enum with the states CREATED, STARTING, RUNNING, STOPPING, STOPPED, and FAILED.

`DeploymentContextImpl` uses three int states: `ST_DEPLOYED`, `ST_UNDEPLOYING`, and `ST_UNDEPLOYED` (`vertx-core/src/main/java/io/vertx/core/impl/deployment/DefaultDeploymentManager.java:166-172`). `deploy` records the deployment while it is in progress, calls `deployment.deploy`, and on success stores it (`DefaultDeploymentManager.java:126-135`). If a parent exists and `addChild` returns false, that success path undeploys the new deployment as an orphan and fails the result instead of publishing it (`DefaultDeploymentManager.java:136-147`). On deploy failure it calls `rollback` (`DefaultDeploymentManager.java:155-158`). `rollback` moves the state to `ST_UNDEPLOYING` and undeploys children, then sets `ST_UNDEPLOYED`. It calls `deployment.cleanup` only when the child result succeeded; a failed child result is returned instead (`DefaultDeploymentManager.java:183-195`).

### Deployment contexts

Each Verticle instance gets its own context. `DefaultDeployment.deploy` loops over the deployment's instances and, for each one, creates a new `CloseFuture` and builds a new context with `vertx.contextBuilder().withDeployment(id).withCloseFuture(closeFuture)` (`vertx-core/src/main/java/io/vertx/core/impl/deployment/DefaultDeployment.java:131-172`). It then runs that instance's `deploy` on that context with `runOnContext` (`DefaultDeployment.java:173-192`).

For the default event-loop threading model the builder is given no event loop. `ContextBuilderImpl.build` then takes `vertx.nettyEventLoopGroup().next()` (`vertx-core/src/main/java/io/vertx/core/impl/ContextBuilderImpl.java:78-81`, `91`). The parent deployment's event loop is not passed. For the worker and virtual-thread models, the first instance's context picks an event loop and later instances of the same deployment reuse that event loop, each still with its own context (`DefaultDeployment.java:139-166`).

The parent link is kept by the deployment manager, not by the context: `DefaultDeploymentManager.deploy(parentID, ...)` looks up the parent deployment and passes it to `new DeploymentContextImpl(deployment, parent, deploymentID)` (`DefaultDeploymentManager.java:117-127`). Undeploy and cleanup close each instance's own context close future (`DefaultDeployment.java:212`, `245`).

Read at the pinned commit on 2026-12-17. This records what the pin does. It does not choose OxVert behavior.

## Cleanup

`undeploy` refuses a second undeploy once the state is `ST_UNDEPLOYED` (`DefaultDeploymentManager.java:216-218`). Otherwise it undeploys children first (`DefaultDeploymentManager.java:220-223`, `202-210`), then calls `deployment.undeploy()`, removes the deployment id, and calls `deployment.cleanup` (`DefaultDeploymentManager.java:225-232`).

`ContextInternal.addCloseHook` adds the hook to the context close future (`ContextInternal.java:498-499`). `ContextImpl.close` closes that future when it is not the owner future, then shuts down the ordered blocking queue on the context event loop, and also shuts down a worker executor's queue when the context executor is a `WorkerExecutor` (`ContextImpl.java:75-86`).

Instance shutdown closes worker pools before `eventLoopGroup.shutdownGracefully(0, 10, TimeUnit.SECONDS)` (`VertxImpl.java:929-950`). That quiet period and timeout are shutdown arguments in this method. This note does not generalize them into an OxVert policy.

## Same-context request/reply

`MessageImpl.reply` sends a reply message when a reply address exists (`vertx-core/src/main/java/io/vertx/core/eventbus/impl/MessageImpl.java:102-106`). The method does not take a lock. `FutureImpl.completeInternal` holds its lock only while it stores the result and takes the listener list (`FutureImpl.java:126-135`). `TaskQueue.execute` holds `synchronized (tasks)` while it submits the runner and enqueues the task (`vertx-core/src/main/java/io/vertx/core/impl/TaskQueue.java:132-146`). That queue lock is the ordered-worker queue, and the callable body cited above runs in `WorkerTask.execute`, which is outside `TaskQueue.execute`.

## Non-findings

- No `Send` / `!Send` distinction exists in the Java types read here.
- No single written assignment policy covers every context. The traced paths are inside `createContext(Thread)`: `eventLoopGroup.next()` for a Vert.x worker, the current event-loop executor for a Vert.x event-loop thread, and `stickyEventLoop()` for every other thread, with `ThreadingModel.EXTERNAL` when a provider executor exists.
- Event-loop queue saturation and a reject-versus-wait policy for `EventLoop.execute` were not specified in the files read here. The traced rejection path is the worker pool's `RejectedExecutionException`.
- Panic and unwind policy were not found. The traced failure path reports a throwable through `ContextImpl.reportException` (`ContextImpl.java:178-187`).
- The 4.5.37 tree was not checked out. Behavior above is 5.2.4 only.
- Whether a worker-context `executeBlocking` completion stays on a worker executor or hops to the paired event loop was not fully traced past `context.execute`.

## Open decisions

| Concept decision | Upstream evidence | OxVert decision |
|---|---|---|
| Async context serialization | Context ordering | undecided |
| Reactor assignment | Execution model | undecided |
| Send / !Send | Non-findings | undecided |
| Queue saturation | Non-findings | undecided |
| Shutdown | Cleanup | undecided |
| Panic isolation | Non-findings | undecided |

# OxVert — a Vert.x-inspired reactive toolkit for Rust

[![CI](https://github.com/kinhluan/oxvert/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/kinhluan/oxvert/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust 1.99.1](https://img.shields.io/badge/rust-1.99.1-orange.svg)](rust-toolchain.toml)

OxVert is a Rust-native **reactive application toolkit** inspired by [Eclipse Vert.x](https://vertx.io/). It runs your code on **multiple event-loop reactors**, binds each piece of work to a **context** that always runs on the same thread, and limits how much work can be queued. It is built on [Tokio](https://tokio.rs/), and every design decision goes through a written [RFC](docs/rfc/README.md) before it is coded.

OxVert is an independent project. It is not an official Eclipse Vert.x port and does not aim to be API-compatible with Vert.x.

> **Status: early M1.** The runtime, context layer, and ResourceScope implementation are experimental. Verticles, the event bus, networking and timers are not implemented yet. Do not use it in production.

## Why OxVert

- **Vert.x execution model, native Rust.** Event-loop reactors, context affinity and "never block the event loop", without a JVM.
- **Lightweight by design.** Fast startup, small idle memory and low idle CPU are goals, inspired by Quarkus. They are measured with a published method ([RFC-0600](docs/rfc/0600-benchmark-methodology.md)), not just claimed.
- **Failure-aware.** A panic in user code is caught and reported. It does not take down the reactor thread.
- **Spec-first.** Behavior is defined in accepted RFCs and checked by unit tests, stress tests and [Loom](https://github.com/tokio-rs/loom) model checking.

## Quick example

```rust
use std::time::Duration;
use oxvert::{Builder, current_context_id};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // One reactor thread by default; `.reactors(n)` adds more. Each runs a Tokio LocalSet.
    let runtime = Builder::new().build()?;
    let context = runtime.create_context();

    // A callback queued from outside runs on the context's reactor.
    context.execute(|| println!("callback on context {:?}", current_context_id()))?;

    // Async tasks stay on the same reactor thread, so they may be !Send.
    context.spawn(async { println!("task on context {:?}", current_context_id()) })?;

    // Stop the reactors and wait for them, with a deadline.
    println!("{:?}", runtime.shutdown(Duration::from_secs(2))?);
    Ok(())
}
```

Run the full example:

```sh
cargo run -p oxvert --example runtime
# or, with Bazelisk
bazelisk run //crates/oxvert:runtime
```

## Install

OxVert is not published to crates.io. Use a tagged pre-release from Git:

```toml
[dependencies]
oxvert = { git = "https://github.com/kinhluan/oxvert", tag = "v0.0.1-alpha.1" }
```

`v0.0.1-alpha.1` is a pre-release: the API will change and M0 is not yet accepted. See the [release notes](docs/releases/v0.0.1-alpha.1.md) and the [changelog](CHANGELOG.md).

## Features available today

- **Multi-reactor runtime:** dedicated reactor threads, each a Tokio current-thread runtime with a `LocalSet`.
- **Context affinity:** stable context identity, context-local state, inline and queued dispatch, and `!Send` async tasks.
- **Bounded admission:** a per-reactor capacity limit; a full queue returns an error and nothing is dropped silently.
- **Context lifecycle:** close, and cleanup on the owning reactor. A single atomic word coordinates close and admission, and Loom model-checks it.
- **Resource ownership:** scopes own child scopes, tasks, and async close hooks. Close runs children in reverse creation order, cancels tasks, then runs hooks in LIFO order. Hook failures and skipped hooks are observable.
- **Panic isolation:** panics in callbacks, task polls, task destructors and local cleanup are caught. Panic reports go into a bounded queue that counts overflow.
- **Graceful shutdown:** deadlines and thread joins, with distinct `Stopped`, `StoppedWithFailures` and `TimedOut` outcomes.

## Not yet implemented

Verticles and deployment, worker pools, timers, the event bus, and networking. See the [roadmap](docs/roadmap.md).

Accepted but not coded yet: `ResourceScope::spawn_local` and `on_close_local` for `!Send` entries (RFC-0202), and the internal `create_deployment_context` (RFC-0100).

Known limits:
- A user callback, poll or destructor that never returns blocks its reactor.
- Dropping the owner joins the reactors without a deadline.
- A local value that holds its own context handle needs an explicit close to break the ownership cycle.

## Build and test

Cargo and Bazel both build the workspace. Rust 1.99.1 is pinned in `rust-toolchain.toml`, and Bazel is pinned in `.bazelversion`. Cargo owns `Cargo.lock`; Bazel resolves dependencies through `rules_rust` and `crate_universe`.

```sh
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
./scripts/check-crate-boundaries.sh     # dependency rules from RFC-0003
./scripts/test-lifecycle-loom.sh        # Loom models for context and scope lifecycle words
bazelisk test //...
```

Stress suite (each case runs in its own child process with a watchdog; seeds are recorded):

```sh
cargo test -p oxvert --test stress -- --nocapture
bazelisk test //crates/oxvert:stress --nocache_test_results --test_output=streamed
```

See [core stress testing](docs/testing/core-stress.md) and [lifecycle Loom checks](docs/testing/lifecycle-loom.md).

## Benchmarks

The M0 benchmark harness measures runtime startup, process cold start, dispatch latency, CPU time per dispatch, and idle RSS and CPU. It follows the accepted [RFC-0600](docs/rfc/0600-benchmark-methodology.md) method:

```sh
./scripts/m0-baseline.sh --machine-idle
```

First record (Apple M1, one reactor, one context): **idle RSS about 1.8 MiB and idle CPU effectively zero**. Startup and dispatch timings were unstable across runs on that laptop, so they are recorded but are not a baseline yet. No figure is a performance target or a CI gate. See [benchmarks](docs/benchmarks/README.md).

## FAQ

**Is OxVert a port of Vert.x to Rust?**
No. It borrows the Vert.x execution model (event loops, contexts, and later verticles and an event bus) and builds it natively in Rust. Code written for Vert.x does not run on it. See [RFC-0002](docs/rfc/0002-vertx-compatibility-model.md).

**How is it different from using Tokio directly?**
Tokio is the engine underneath. OxVert adds the application layer: contexts that stay on one thread, bounded admission, isolated panics, and an owned lifecycle with shutdown deadlines.

**Why not build on actix?**
actix-rt's arbiter has the same shape as an OxVert reactor: a thread running a Tokio current-thread runtime with a `LocalSet`. But its queue is unbounded, `do_send` ignores mailbox capacity, and actor stop hooks are synchronous with no deadline. OxVert's accepted RFCs exist to guarantee bounded admission, reported panics, and async cleanup with deadlines. [RFD-0002](docs/rfd/0002-prior-art-rust-runtimes.md) compares actix, ractor, glommio and Tokio's local runtimes in detail.

**Is it production-ready?**
No. The M0 runtime and context code is in place, and M1 (ResourceScope first) is in progress. M0 is not yet accepted: it still needs stable startup, dispatch, and build baselines. APIs will change.

## Documentation

- [Documentation map](docs/README.md)
- [Vision](docs/vision.md) · [Architecture](docs/architecture.md) · [Roadmap](docs/roadmap.md)
- [RFC index](docs/rfc/README.md) · [RFD index](docs/rfd/README.md) · [Upstream Vert.x pin](docs/upstream/vertx-pin.md)
- [Changelog](CHANGELOG.md)

## License

Licensed under the [Apache License, Version 2.0](LICENSE). Copyright 2026 luan.bui.

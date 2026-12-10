# OxVert

**Status:** Early M0 implementation. The `oxvert` facade exposes the runtime and contexts. Foundation RFCs and lifecycle corrections are accepted; stress validation and a measured performance baseline remain pending. Public APIs are experimental.

OxVert is a Rust-native reactive application toolkit inspired by Eclipse Vert.x. It is an independent project, not an official Eclipse Vert.x port.

OxVert also takes inspiration from Quarkus: fast startup, a small runtime footprint, and measured CPU and memory efficiency are design goals, not measured results.

## Documentation

- [Documentation map](docs/README.md)
- [Vision](docs/vision.md)
- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [RFC index](docs/rfc/README.md)
- [Upstream pin](docs/upstream/vertx-pin.md)

## Run the example

The example creates a runtime and context, runs a callback and an async task, collects their results, and shuts down the reactors.

With Rust installed through rustup, Cargo uses the version pinned in `rust-toolchain.toml`:

```sh
cargo run -p oxvert --example runtime
```

Or use Bazelisk, which selects the Bazel version pinned in `.bazelversion`:

```sh
bazelisk run //crates/oxvert:runtime
```

## Build and test

Bazel builds and tests the workspace alongside Cargo. Cargo owns `Cargo.lock`; Bazel integrates dependencies through `rules_rust` and `crate_universe`.

```sh
bazelisk test //...
cargo test --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
./scripts/check-crate-boundaries.sh
```

Rust and Bazel versions are pinned. Remote cache and remote execution are not configured yet.

## Available today

- Dedicated reactor threads using Tokio current-thread runtimes and `LocalSet`.
- Context affinity and identity, local state, local and cross-thread task dispatch.
- Bounded task admission, context close, and cleanup on the owning reactor.
- Panic isolation for callbacks, task polls/destructors, and local cleanup; bounded panic reports with observable overflow.
- Shutdown deadlines and thread joining, including a distinct outcome for stopped reactors with failures.

## Next milestones and limits

The next step is concurrent stress validation, followed by a reproducible baseline under [RFC-0600](docs/rfc/0600-benchmark-methodology.md). No runtime performance results or production-readiness claims are available yet.

ResourceScope, verticles, deployment, worker pools, timers, and the event bus are not implemented. Non-returning user callbacks, polls, or destructors can block a reactor; owner Drop joins without a deadline. Local values retaining their context handles require explicit close to break the ownership cycle. See the [current architecture](docs/architecture.md) and [roadmap](docs/roadmap.md).

## License

Licensed under the [Apache License, Version 2.0](LICENSE). Copyright 2026 luan.bui.

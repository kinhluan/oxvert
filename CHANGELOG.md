# Changelog

All notable changes to OxVert are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions follow [Semantic Versioning](https://semver.org/); before 0.1.0 every release, including a patch release, may break the API.

Crates are not published to crates.io. Each release is a Git tag and a GitHub release.

## [Unreleased]

## [0.0.1-alpha.1] - 2026-12-17

First pre-release. It is a snapshot of the M0 runtime and context code and of the early M1 resource-ownership code. M0 is **not accepted** yet: the Linux timing baseline and the build baseline are still missing (see [M0 acceptance status](docs/roadmap.md#m0-acceptance-status)). The API is unstable and the code is experimental. Do not use it in production.

### Added

- Multi-reactor runtime (RFC-0100): `Builder` and `Runtime`. Each reactor is a dedicated thread that runs a Tokio current-thread runtime with a `LocalSet`. The provisional defaults are 1 reactor and 32 admission permits per reactor; both are configurable with `Builder::reactors` and `Builder::capacity`.
- Bounded admission (RFC-0100): a full reactor queue returns an error; work is never dropped silently.
- Contexts (RFC-0101): `Context` and `ContextSend` with stable reactor affinity, context-local state (`LocalMap`), inline and queued dispatch, and `!Send` async tasks. `current_context_id` and `current_reactor_id` identify the running context.
- Context lifecycle (RFC-0101): close with cleanup on the owning reactor. One atomic word coordinates close and admission, and Loom model-checks it.
- Panic isolation (RFC-0100): panics in callbacks, task polls, task destructors and local cleanup are caught and reported through a bounded queue that counts overflow.
- Graceful shutdown (RFC-0100): deadlines, thread joins, and the outcomes `Stopped`, `StoppedWithFailures` and `TimedOut`. A deadline too large to represent waits with no deadline instead of panicking.
- Resource ownership, experimental (RFC-0202): `ResourceScope` with child scopes, owned tasks and async close hooks. Close runs children, cancels tasks, then runs hooks in LIFO order. The first close fixes the cleanup deadline, and the final outcome is stored behind a `Notify`.
- Tooling: CI with `rustfmt`, Clippy (`-D warnings`), workspace tests, Loom model checks, a crate-boundary checker, Bazel tests and stress tests; an RFC-0600 runtime benchmark harness example.
- Documentation: accepted RFC-0000, 0001, 0002, 0003, 0005, 0100, 0101, 0202 and 0600; Draft RFC-0200 (Verticle) and RFC-0201 (deployment); the Vert.x pin, architecture, roadmap and benchmark records.

### Not yet implemented

- RFC-0202 `ResourceScope::spawn_local` and `on_close_local` for `!Send` entries (accepted, specification only).
- RFC-0100 internal `create_deployment_context` (accepted, specification only).
- Verticles and deployment (RFC-0200, RFC-0201, Draft), the event bus, timers, worker pools and networking.

[Unreleased]: https://github.com/kinhluan/oxvert/compare/v0.0.1-alpha.1...HEAD
[0.0.1-alpha.1]: https://github.com/kinhluan/oxvert/releases/tag/v0.0.1-alpha.1

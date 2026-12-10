# RFC-0003 — Architecture and Module Boundaries

- Status: Draft
- Authors:
- Created: 2026-12-10
- Updated: 2026-12-10
- Depends on: 0001, 0002
- Tracking issue:
- Upstream reference (tag/commit/path): Vert.x 5.2.4, commit 52484be1a68f5edf858809e093ef98453af434e5, recorded in [vertx-pin.md](../upstream/vertx-pin.md). This RFC does not describe that source's behavior.

## Summary

OxVert starts as three crates. The facade depends on the core and the event bus. The event bus depends on the core. The core does not depend on either of the other two.

## Motivation

The concept fixes a dependency direction so networking, clustering, and observability cannot become dependencies of the core by accident.

## Goals and non-goals

Goals:

- Name the three initial crates and the allowed dependency edges.
- Name the optional crates that are not created yet.

Non-goals:

- Specifying reactor, context, or event-bus behavior.
- Adding Tokio, Bazel, or a public builder API in this RFC.

## Upstream behavior and compatibility

The pin above is the upstream reference for later compatibility work. Behavior notes live in [m0-contracts.md](../upstream/m0-contracts.md). This RFC does not restate them.

## Proposed design

Crates:

| Crate | Responsibility |
|---|---|
| `oxvert` | Facade |
| `oxvert-core` | Reactor, runtime, context, scheduler, worker, timer, resource, verticle, deployment |
| `oxvert-eventbus` | Registry, dispatcher, envelope, codec |

Allowed edges:

- `oxvert` depends on `oxvert-core` and `oxvert-eventbus`.
- `oxvert-eventbus` depends on `oxvert-core`.
- `oxvert-core` depends on neither.

The core's eventual runtime dependency is Tokio, added when RFC-0100 names the features it needs. This draft does not add that dependency.

These crates are not created by this RFC: `oxvert-net`, `oxvert-http`, `oxvert-web`, `oxvert-cluster`, `oxvert-bridge`, `oxvert-metrics`, `oxvert-macros`. Each waits until a later RFC justifies it.

Cargo is the first build system. Bazel waits until a compilation baseline exists.

## Public API and examples

None for this draft. The concept's builder sketch is not a commitment of this RFC.

## Normative semantics and invariants

- No edge runs from `oxvert-core` to `oxvert` or to `oxvert-eventbus`.
- Networking, clustering, and observability stay out of the core crate graph.
- An optional crate named above is absent until a later change adds it.

## Concurrency, ownership and failure modes

None for this draft.

## Resource limits and shutdown

None for this draft.

## Compile-time and runtime impact

Crate boundaries are a compile-time constraint. Whether three crates are faster than one is unmeasured. RFC-0005 forbids treating an extra crate as an automatic win.

## Security and observability

Observability is one of the optional crates. It is not a core dependency.

## Alternatives and trade-offs

A single crate would make the dependency rule invisible to Cargo. The concept chooses three crates so the rule is structural. More crates than these three are deferred until measured.

## Conformance tests and benchmarks

The workspace boundary check in the startup plan fails the build if `oxvert-core` depends on the facade or the event bus, and if any manifest depends on Tokio before RFC-0100 adds it.

## Migration / compatibility

None for this draft.

## Unresolved questions

RFC-0002 has not written the compatibility matrix this module graph will be compared against.

## References

- [oxvert-concept.md](../oxvert-concept.md) section 4
- [architecture.md](../architecture.md)

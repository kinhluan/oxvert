# OxVert Vision

**Status:** Draft / pre-implementation

Derived from [oxvert-concept.md](oxvert-concept.md) section 1. This file adds no goals.

> Inspired by Vert.x. Built for Rust.

## Vision

OxVert is a Rust-native reactive application toolkit inspired by Eclipse Vert.x. It aims to unify context-oriented concurrency, event-driven communication, deployment lifecycle and resource ownership without sacrificing Rust's memory safety or developer productivity.

**Fast to compile. Fast to start. Fast to react. Built to scale.**

The name combines Ox (oxide, evoking Rust) and Vert (Vertex, Verticle and Vert.x). OxVert is an independent project, not an official Eclipse Vert.x port.

**Language:** Rust, edition 2024 (proposed).

**Working name history:** Ganglia → OxVert.

## Design principles

- Port the semantics, not the implementation.
- Strongly typed public APIs, selectively type-erased internals.
- Context-oriented concurrency rather than a thin wrapper over Tokio.
- Explicit lifecycle and bounded resource consumption.
- Compile-time efficiency as a first-class engineering constraint.
- Quarkus-inspired resource efficiency: fast startup, a small runtime footprint, and measured CPU and memory costs without sacrificing build feedback.
- Minimal default dependencies; optional integrations.
- Specification-driven engineering: upstream research → RFC → implementation → conformance tests → benchmarks.
- Rust-native async/await, ownership and error handling; do not recreate Java abstractions unnecessarily.

## Non-goals for the initial release

No custom async runtime, full Java API compatibility, HTTP framework, ORM, distributed cluster, mandatory procedural macros or Mutiny clone. Do not claim wire compatibility, production readiness or performance superiority without evidence.

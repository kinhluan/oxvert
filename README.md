# OxVert

**Status:** Foundation RFCs accepted. Reactor and context run in `oxvert-core`. Verticle, deployment, and the event bus are not implemented.

OxVert is a Rust-native reactive application toolkit inspired by Eclipse Vert.x. It is an independent project, not an official Eclipse Vert.x port.

OxVert also takes inspiration from Quarkus: fast startup, a small runtime footprint, and measured CPU and memory efficiency are design goals, not measured results.

## Documentation

- [Documentation map](docs/README.md)
- [Vision](docs/vision.md)
- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [RFC index](docs/rfc/README.md)
- [Upstream pin](docs/upstream/vertx-pin.md)

## Not implemented yet

Verticle, deployment, and the event bus. Reactor and context behavior is in `oxvert-core`. RFC-0100 and RFC-0101 stay Accepted. See the [M0 gate](docs/roadmap.md#m0-gate).

## License

Licensed under the [Apache License, Version 2.0](LICENSE). Copyright 2026 luan.bui.

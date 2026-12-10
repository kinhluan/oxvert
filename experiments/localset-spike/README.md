# LocalSet scheduling spike

This program is not a product crate. The workspace root excludes `experiments`.

It records what Tokio 1.54.1 does with a current-thread runtime and a `LocalSet` when a task wakes itself beside a later submission. RFC-0100 cites the run in `RESULT.txt`.

## Run

From this directory:

```text
cargo run --offline --quiet
```

The recorded run used rustc 1.99.1 (`58cf8f9c3`, 2026-10-13). The dependency is Tokio 1.54.1 with default features off and features `rt` and `sync` only.

`RESULT.txt` is stdout, then the panic hook line from the caught panic. The process exits 0 after the wrapper line.

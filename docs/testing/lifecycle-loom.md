# Lifecycle atomic model check

The core uses one atomic word for a context's closed bit and in-flight unit
count. The Loom test runs the same `Lifecycle` implementation used by the
runtime and explores possible orderings between admission, close, and unit
completion. It asserts that cleanup is selected exactly once and that no unit
can begin after close.

| Test | Scenario |
|---|---|
| `close_and_admit_select_cleanup_once` | One admission races one close |
| `concurrent_closes_and_last_unit_select_cleanup_once` | One unit is admitted first; two closes race the end of that unit. At most one close wins, and the word ends closed with a zero count |

The second scenario fails if `close` stops checking that the closed bit was
previously clear. The first scenario alone does not catch that mistake.

Run it locally with:

```sh
./scripts/test-lifecycle-loom.sh
```

The CI workflow runs this bounded model check on every push and pull request.
The test is separate from the normal suite because it compiles the lifecycle
atomic against Loom's instrumented atomic type. It covers this atomic protocol
only; it does not model the whole runtime, Tokio scheduling, or context-local
cleanup code.

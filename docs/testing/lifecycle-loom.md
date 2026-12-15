# Lifecycle atomic model check

The context lifecycle uses one atomic word for a context's closed bit and
in-flight unit count. ResourceScope uses a second packed word for bounded
registrations, in-flight publication, and the Open-to-Closing transition. Loom
runs these production atomic implementations and explores close/admission
interleavings.

| Test | Scenario |
|---|---|
| `close_and_admit_select_cleanup_once` | One admission races one close |
| `concurrent_closes_and_last_unit_select_cleanup_once` | One unit is admitted first; two closes race the end of that unit. At most one close wins, and the word ends closed with a zero count |
| `registration_racing_close_is_published_or_refused` | Scope registration races close. The entry is published and cleanup starts once, or registration is rejected; it cannot be accepted and lost |

The second scenario fails if `close` stops checking that the closed bit was
previously clear. The first scenario alone does not catch that mistake.

Run it locally with:

```sh
./scripts/test-lifecycle-loom.sh
```

The CI workflow runs this bounded model check on every push and pull request.
These tests are separate from the normal suite because they compile lifecycle
atomics against Loom's instrumented atomic type. They cover those protocols
only; they do not model the whole runtime, Tokio scheduling, or cleanup code.

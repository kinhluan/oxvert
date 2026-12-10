# Bazel beside Cargo — technical review — 2026-12-10

Reviewer: agent technical review. This file is not an RFC-0000 acceptance decision.

Reviewed commit: `78a5dd48464938fa6a911875be2aaa14e9bd9799`.

The commit author is `luan.bui <luanbhk@gmail.com>`. The decision row names login `kinhluan`, the GitHub owner of `kinhluan/oxvert`, because the project owner instructed that record under the solo-maintainer case. This file does not decide. It does not assert that the commit author and that login are the same person.

## Scope

The commit changes the Bazel sentences in RFC-0003 and RFC-0005. The same commit repeats that wording in the concept, `docs/architecture.md` as of that commit, and the roadmap. Those repeats are the same wording. They are not separate RFC acceptances.

The earlier row `1a67932ea517dc4a91a684b4e9c79217f4a5ab69` records that commit only. It does not cover these sentences.

RFC-0003 proposed design, after the commit:

> Cargo owns the lockfile and stays the compatibility build. Bazel builds and tests the three crates beside Cargo. Remote cache, remote execution, and a measured compilation baseline are later work.

RFC-0005 proposed design, after the commit:

> `sccache`, the Cranelift backend, and alternative linkers are candidates to evaluate independently. They are not adopted here. Bazel may build and test the workspace beside Cargo. That path is not a measured baseline and does not make these aspirational timings a CI gate. Remote cache and remote execution stay unevaluated.

## Evidence check

- Cargo stays the compatibility build and the owner of the lockfile.
- Bazel builds and tests the three crates beside Cargo. The sentences do not make Bazel a product dependency of `oxvert-core`.
- Remote cache, remote execution, and a measured compilation baseline stay later work.
- The RFC-0005 timings are not a CI gate. `sccache`, the Cranelift backend, and alternative linkers stay unevaluated.
- RFC-0003 still lists this non-goal, unchanged by the commit: "Adding Tokio, Bazel, or a public builder API in this RFC." The reading that fits both sentences: this RFC does not add Bazel as a product dependency or as a required module. The workspace may still be built and tested by Bazel beside Cargo.

## Findings

No blocking defect in the revised sentences. Status stays Accepted. This review does not add a Bazel bullet to the RFC-0005 normative invariants. Benchmark cells stay unmeasured. RFC-0603 remains a reserved index row, not a written RFC.

## Decision

The project owner instructed acceptance of this commit for RFC-0003 and then RFC-0005. RFC-0005 depends on RFC-0003, so the RFC-0003 row records acceptance of this commit before the RFC-0005 row is treated as accepted. Both rows name the same reviewed commit and the same issue. The stable id is https://github.com/kinhluan/oxvert/issues/3. The row that records the decision is in each RFC. This file is the written review that row refers to.

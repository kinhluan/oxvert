#!/usr/bin/env python3
"""Failures the cargo-metadata boundary check must report.

Each test names a graph cargo metadata can emit and the verdict the
check must return. The fixtures are hand-written. They are not produced
by the checker.
"""

import json
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from check_crate_boundaries import bazel_violations, tokio_allowed_by_status, violations


def edge(name, rename=None, kind=None):
    item = {"name": name, "kind": kind}
    if rename is not None:
        item["rename"] = rename
    return item


def package(name, deps=None, description=""):
    return {
        "name": name,
        "id": "path+file:///ws/%s#0.0.0" % name,
        "description": description,
        "dependencies": list(deps or []),
    }


def workspace(*members, extra=()):
    packages = list(members) + list(extra)
    return {
        "packages": packages,
        "workspace_members": [item["id"] for item in members],
    }


def versioned(name, version, deps=None):
    return {
        "name": name,
        "version": version,
        "id": "registry+https://example.invalid#%s@%s" % (name, version),
        "dependencies": list(deps or []),
    }


def resolve_node(pkg_id, edges):
    return {
        "id": pkg_id,
        "deps": [
            {
                "name": dep_name,
                "pkg": dep_pkg,
                "dep_kinds": [{"kind": kind, "target": None}],
            }
            for dep_name, dep_pkg, kind in edges
        ],
    }


def with_resolve(graph):
    """Add the resolve graph cargo metadata would emit for unique package names.

    A dependency name that matches no package becomes one stub package.
    Two packages with the same name are ambiguous: the caller sets
    `resolve.nodes` itself and chooses the package id on each edge.
    """
    packages = list(graph["packages"])
    by_name = {}
    for pkg in packages:
        by_name.setdefault(pkg["name"], []).append(pkg)
    nodes = []
    stubs = []
    for pkg in list(packages):
        deps = []
        for dep in pkg.get("dependencies") or []:
            matches = by_name.get(dep["name"], [])
            if len(matches) > 1:
                raise AssertionError("ambiguous package name %s" % dep["name"])
            if len(matches) == 1:
                dep_id = matches[0]["id"]
            else:
                dep_id = "registry+https://example.invalid#%s@0.0.0" % dep["name"]
                stub = {"name": dep["name"], "id": dep_id, "dependencies": []}
                stubs.append(stub)
                by_name[dep["name"]] = [stub]
            deps.append(
                {
                    "name": dep.get("rename") or dep["name"],
                    "pkg": dep_id,
                    "dep_kinds": [{"kind": dep.get("kind"), "target": None}],
                }
            )
        nodes.append({"id": pkg["id"], "deps": deps})
    for stub in stubs:
        packages.append(stub)
        nodes.append({"id": stub["id"], "deps": []})
    resolved = dict(graph)
    resolved["packages"] = packages
    resolved["resolve"] = {"nodes": nodes}
    return resolved


def _set_features(graph, name, features):
    by_id = {pkg["id"]: pkg for pkg in graph["packages"]}
    matched = False
    for node in graph["resolve"]["nodes"]:
        if by_id[node["id"]]["name"] == name:
            node["features"] = list(features)
            matched = True
    if not matched:
        raise AssertionError("no resolve node named %s" % name)


def good_graph(core_deps=None, bus_deps=None, facade_deps=None, description="", extra=()):
    core = package("oxvert-core", core_deps, description=description)
    bus = package("oxvert-eventbus", bus_deps if bus_deps is not None else [edge("oxvert-core")])
    facade = package(
        "oxvert",
        facade_deps
        if facade_deps is not None
        else [edge("oxvert-core"), edge("oxvert-eventbus")],
    )
    return with_resolve(workspace(core, bus, facade, extra=extra))


class BoundaryCheck(unittest.TestCase):
    def test_renamed_eventbus_dependency_is_still_forbidden(self):
        # A rename such as `bus = { package = "oxvert-eventbus" }` keeps
        # the package name in metadata and hides it from a path grep.
        graph = good_graph(core_deps=[edge("oxvert-eventbus", rename="bus")])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            ["oxvert-core must not depend on oxvert-eventbus"],
        )

    def test_renamed_facade_dependency_is_still_forbidden(self):
        graph = good_graph(core_deps=[edge("oxvert", rename="facade")])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            [
                "oxvert-core must not depend on oxvert",
                "oxvert-core must not depend on oxvert-eventbus",
            ],
        )

    def test_cluster_crate_in_core_is_forbidden(self):
        graph = good_graph(core_deps=[edge("oxvert-cluster")])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            ["oxvert-core must not depend on oxvert-cluster"],
        )

    def test_dev_dependency_on_cluster_is_forbidden(self):
        graph = good_graph(core_deps=[edge("oxvert-cluster", kind="dev")])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            ["oxvert-core must not depend on oxvert-cluster"],
        )

    def test_transitive_hyper_in_core_is_forbidden(self):
        helper = package("helper", [edge("hyper")])
        graph = good_graph(core_deps=[edge("helper")], extra=(helper,))
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            ["oxvert-core must not depend on hyper"],
        )

    def test_prefixed_networking_crate_in_core_is_forbidden(self):
        graph = good_graph(core_deps=[edge("oxvert-net-tcp")])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            ["oxvert-core must not depend on oxvert-net-tcp"],
        )

    def test_h2_in_core_is_forbidden(self):
        graph = good_graph(core_deps=[edge("h2")])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            ["oxvert-core must not depend on h2"],
        )

    def test_other_networking_crates_in_core_are_forbidden(self):
        for name in ("axum", "tonic", "oxvert-http", "oxvert-web", "oxvert-bridge", "oxvert-metrics"):
            with self.subTest(name=name):
                graph = good_graph(core_deps=[edge(name)])
                self.assertEqual(
                    violations(graph, tokio_allowed=False),
                    ["oxvert-core must not depend on %s" % name],
                )

    def test_build_dependency_on_tokio_fails_while_disallowed(self):
        # The facade reaches tokio through the event bus, so both closures fail.
        graph = good_graph(bus_deps=[edge("oxvert-core"), edge("tokio", kind="build")])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            [
                "oxvert must not depend on tokio",
                "oxvert-eventbus must not depend on tokio",
            ],
        )

    def test_text_outside_dependencies_does_not_fail(self):
        graph = good_graph(description="later we may discuss tokio in a comment")
        self.assertEqual(violations(graph, tokio_allowed=False), [])

    def test_tokio_anywhere_fails_while_disallowed(self):
        graph = good_graph(facade_deps=[edge("oxvert-core"), edge("oxvert-eventbus"), edge("tokio")])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            ["oxvert must not depend on tokio"],
        )

    def test_tokio_in_core_passes_only_when_allowed(self):
        graph = good_graph(core_deps=[edge("tokio")])
        _set_features(graph, "tokio", ["rt", "sync", "time"])
        self.assertEqual(violations(graph, tokio_allowed=True), [])

    def test_tokio_feature_allowlist_is_rt_sync_time(self):
        # RFC-0100 conformance test of the same name.
        graph = good_graph(core_deps=[edge("tokio")])
        _set_features(graph, "tokio", ["rt", "sync", "time"])
        self.assertEqual(violations(graph, tokio_allowed=True), [])
        for feature in ("full", "macros", "net", "fs", "io-util", "process", "signal", "rt-multi-thread"):
            with self.subTest(feature=feature):
                _set_features(graph, "tokio", ["rt", "sync", "time", feature])
                self.assertEqual(
                    violations(graph, tokio_allowed=True),
                    ["tokio features must be a subset of rt, sync, and time: %s" % feature],
                )

    def test_tokio_missing_a_required_feature_fails(self):
        graph = good_graph(core_deps=[edge("tokio")])
        _set_features(graph, "tokio", ["rt", "sync"])
        self.assertEqual(
            violations(graph, tokio_allowed=True),
            ["tokio must enable rt, sync, and time; missing: time"],
        )

    def test_tokio_rt_sync_and_time_pass_when_allowed(self):
        graph = good_graph(core_deps=[edge("tokio")])
        _set_features(graph, "tokio", ["sync", "rt", "time"])
        self.assertEqual(violations(graph, tokio_allowed=True), [])

    def test_tokio_full_macros_and_net_fail_when_allowed(self):
        graph = good_graph(core_deps=[edge("tokio")])
        _set_features(graph, "tokio", ["rt", "sync", "time", "full", "macros", "net"])
        self.assertEqual(
            violations(graph, tokio_allowed=True),
            ["tokio features must be a subset of rt, sync, and time: full, macros, net"],
        )

    def test_tokio_features_are_not_checked_while_disallowed(self):
        graph = good_graph(core_deps=[edge("tokio")])
        _set_features(graph, "tokio", ["full", "macros", "net"])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            [
                "oxvert must not depend on tokio",
                "oxvert-core must not depend on tokio",
                "oxvert-eventbus must not depend on tokio",
            ],
        )

    def test_eventbus_requires_a_normal_core_dependency(self):
        graph = good_graph(bus_deps=[edge("oxvert-core", kind="dev")])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            ["oxvert-eventbus must depend on oxvert-core"],
        )

    def test_facade_requires_both_normal_dependencies(self):
        graph = good_graph(facade_deps=[edge("oxvert-core")])
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            ["oxvert must depend on oxvert-eventbus"],
        )

    def test_other_version_of_the_same_name_is_not_reachable(self):
        # helper 2.0.0 depends on hyper. The resolve edge from core selects helper 1.0.0.
        # A walk that unions every package named helper reports a dependency core does not have.
        core = package("oxvert-core", [edge("helper")])
        bus = package("oxvert-eventbus", [edge("oxvert-core")])
        facade = package("oxvert", [edge("oxvert-core"), edge("oxvert-eventbus")])
        helper_v1 = versioned("helper", "1.0.0")
        helper_v2 = versioned("helper", "2.0.0", [edge("hyper")])
        hyper = versioned("hyper", "1.0.0")
        graph = workspace(core, bus, facade, extra=(helper_v1, helper_v2, hyper))
        graph["resolve"] = {
            "nodes": [
                resolve_node(core["id"], [("helper", helper_v1["id"], None)]),
                resolve_node(helper_v1["id"], []),
                resolve_node(helper_v2["id"], [("hyper", hyper["id"], None)]),
                resolve_node(hyper["id"], []),
                resolve_node(bus["id"], [("oxvert-core", core["id"], None)]),
                resolve_node(
                    facade["id"],
                    [("oxvert-core", core["id"], None), ("oxvert-eventbus", bus["id"], None)],
                ),
            ]
        }
        self.assertEqual(violations(graph, tokio_allowed=False), [])

    def test_resolved_package_id_reaches_that_versions_dependency(self):
        # The package dependency list is empty. Only the resolve edge selects helper 2.0.0.
        core = package("oxvert-core")
        bus = package("oxvert-eventbus", [edge("oxvert-core")])
        facade = package("oxvert", [edge("oxvert-core"), edge("oxvert-eventbus")])
        helper_v1 = versioned("helper", "1.0.0")
        helper_v2 = versioned("helper", "2.0.0")
        hyper = versioned("hyper", "1.0.0")
        graph = workspace(core, bus, facade, extra=(helper_v1, helper_v2, hyper))
        graph["resolve"] = {
            "nodes": [
                resolve_node(core["id"], [("helper", helper_v2["id"], None)]),
                resolve_node(helper_v1["id"], []),
                resolve_node(helper_v2["id"], [("hyper", hyper["id"], None)]),
                resolve_node(hyper["id"], []),
                resolve_node(bus["id"], [("oxvert-core", core["id"], None)]),
                resolve_node(
                    facade["id"],
                    [("oxvert-core", core["id"], None), ("oxvert-eventbus", bus["id"], None)],
                ),
            ]
        }
        self.assertEqual(
            violations(graph, tokio_allowed=False),
            ["oxvert-core must not depend on hyper"],
        )

    def test_optional_dependency_omitted_from_resolve_is_not_reachable(self):
        # packages[].dependencies can list an optional crate that this metadata did not activate.
        graph = good_graph()
        core = next(pkg for pkg in graph["packages"] if pkg["name"] == "oxvert-core")
        core["dependencies"].append({"name": "hyper", "kind": None, "optional": True})
        self.assertEqual(violations(graph, tokio_allowed=False), [])

    def test_missing_core_member_fails(self):
        bus = package("oxvert-eventbus", [edge("oxvert-core")])
        facade = package("oxvert", [edge("oxvert-core"), edge("oxvert-eventbus")])
        graph = with_resolve(workspace(bus, facade))
        self.assertEqual(violations(graph, tokio_allowed=False), ["missing workspace member oxvert-core"])

    def test_status_header_decides_tokio_and_prose_does_not(self):
        text = textwrap.dedent(
            """\
            - Status: Draft
            - Authors:

            This sentence mentions Status: Accepted and must not allow tokio.
            """
        )
        self.assertFalse(tokio_allowed_by_status(text))
        self.assertTrue(tokio_allowed_by_status("- Status: Accepted\n"))
        self.assertTrue(tokio_allowed_by_status("- Status: Implemented\n"))
        self.assertFalse(tokio_allowed_by_status("- Status: Rejected\n"))
        self.assertFalse(tokio_allowed_by_status("- Status: Proposed\n"))

    def test_cli_uses_draft_status_from_the_rfc_file(self):
        graph = good_graph(facade_deps=[edge("oxvert-core"), edge("oxvert-eventbus"), edge("tokio")])
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            metadata = root / "metadata.json"
            rfc = root / "rfc.md"
            metadata.write_text(json.dumps(graph))
            rfc.write_text("- Status: Draft\n")
            result = subprocess.run(
                [
                    sys.executable,
                    str(Path(__file__).resolve().parent / "check_crate_boundaries.py"),
                    "--metadata",
                    str(metadata),
                    "--rfc",
                    str(rfc),
                ],
                check=False,
                capture_output=True,
                text=True,
            )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("oxvert must not depend on tokio", result.stderr)


def _builds(core, eventbus, facade):
    return [
        ("oxvert-core", core),
        ("oxvert-eventbus", eventbus),
        ("oxvert", facade),
    ]


CORE_BUILD = """
load("@crates//:defs.bzl", "all_crate_deps")
rust_library(
    name = "oxvert-core",
    deps = all_crate_deps(normal = True),
)
"""

EVENTBUS_BUILD = """
rust_library(
    name = "oxvert-eventbus",
    deps = ["//crates/oxvert-core:oxvert-core"],
)
"""

FACADE_BUILD = """
rust_library(
    name = "oxvert",
    deps = [
        "//crates/oxvert-core:oxvert-core",
        "//crates/oxvert-eventbus:oxvert-eventbus",
    ],
)
"""


class BazelBuildCheck(unittest.TestCase):
    def test_explicit_edges_match_the_crate_graph(self):
        self.assertEqual(
            bazel_violations(
                _builds(CORE_BUILD, EVENTBUS_BUILD, FACADE_BUILD),
                tokio_allowed=True,
            ),
            [],
        )

    def test_core_eventbus_label_is_forbidden_when_cargo_graph_is_clean(self):
        core = CORE_BUILD.replace(
            "all_crate_deps(normal = True)",
            'all_crate_deps(normal = True) + ["//crates/oxvert-eventbus:oxvert-eventbus"]',
        )
        self.assertIn(
            "oxvert-core BUILD.bazel must not depend on oxvert-eventbus",
            bazel_violations(_builds(core, EVENTBUS_BUILD, FACADE_BUILD), tokio_allowed=True),
        )

    def test_core_hyper_label_is_forbidden(self):
        core = """
rust_library(
    name = "oxvert-core",
    deps = ["@crates//:hyper-1.4.1"],
)
"""
        self.assertIn(
            "oxvert-core BUILD.bazel must not depend on hyper",
            bazel_violations(_builds(core, EVENTBUS_BUILD, FACADE_BUILD), tokio_allowed=True),
        )

    def test_comment_does_not_count_as_a_dependency(self):
        core = CORE_BUILD + '# deps = ["@crates//:hyper"]\n'
        self.assertEqual(
            bazel_violations(
                _builds(core, EVENTBUS_BUILD, FACADE_BUILD),
                tokio_allowed=True,
            ),
            [],
        )

    def test_eventbus_without_core_fails(self):
        eventbus = """
rust_library(
    name = "oxvert-eventbus",
    deps = [],
)
"""
        self.assertIn(
            "oxvert-eventbus BUILD.bazel must depend on oxvert-core",
            bazel_violations(_builds(CORE_BUILD, eventbus, FACADE_BUILD), tokio_allowed=True),
        )

    def test_facade_without_eventbus_fails(self):
        facade = """
rust_library(
    name = "oxvert",
    deps = ["//crates/oxvert-core:oxvert-core"],
)
"""
        self.assertIn(
            "oxvert BUILD.bazel must depend on oxvert-eventbus",
            bazel_violations(_builds(CORE_BUILD, EVENTBUS_BUILD, facade), tokio_allowed=True),
        )

    def test_tokio_label_fails_while_disallowed(self):
        core = """
rust_library(
    name = "oxvert-core",
    deps = ["@crates//:tokio"],
)
"""
        self.assertIn(
            "oxvert-core BUILD.bazel must not depend on tokio",
            bazel_violations(_builds(core, EVENTBUS_BUILD, FACADE_BUILD), tokio_allowed=False),
        )

    def test_repository_build_files_have_no_extra_edges(self):
        root = Path(__file__).resolve().parents[1]
        files = [
            (name, (root / "crates" / name / "BUILD.bazel").read_text())
            for name in ("oxvert-core", "oxvert-eventbus", "oxvert")
        ]
        self.assertEqual(bazel_violations(files, tokio_allowed=True), [])


if __name__ == "__main__":
    unittest.main()

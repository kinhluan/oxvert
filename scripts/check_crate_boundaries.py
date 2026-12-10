#!/usr/bin/env python3
"""Check the workspace dependency graph from cargo metadata.

Edges come from resolve.nodes and are followed by package id. Packages
that share a name stay separate. A rename in deps[].name is ignored.
"""

import argparse
import json
import sys
from pathlib import Path

FORBIDDEN_EXACT = {"oxvert", "oxvert-eventbus", "hyper", "axum", "tonic", "h2"}
FORBIDDEN_PREFIXES = (
    "oxvert-net",
    "oxvert-http",
    "oxvert-web",
    "oxvert-cluster",
    "oxvert-bridge",
    "oxvert-metrics",
)
NORMAL_KINDS = {None, "normal"}
REQUIRED_MEMBERS = ("oxvert-core", "oxvert-eventbus", "oxvert")
ALLOWED_TOKIO_FEATURES = {"rt", "sync"}


def tokio_allowed_by_status(text):
    for line in text.splitlines():
        if line.startswith("- Status:"):
            status = line.split(":", 1)[1].strip()
            return status in {"Accepted", "Implemented"}
    return False


def _forbidden(name):
    if name in FORBIDDEN_EXACT:
        return True
    return any(name == prefix or name.startswith(prefix + "-") for prefix in FORBIDDEN_PREFIXES)


def _by_id(metadata):
    return {package.get("id"): package for package in metadata.get("packages") or []}


def _nodes(metadata):
    nodes = {}
    for node in (metadata.get("resolve") or {}).get("nodes") or []:
        nodes[node.get("id")] = node
    return nodes


def _kind_entries(dep):
    entries = dep.get("dep_kinds")
    if entries is None:
        return [{"kind": None}]
    return entries


def _members(metadata, by_id):
    members = []
    for member_id in metadata.get("workspace_members") or []:
        package = by_id.get(member_id)
        if package is not None:
            members.append(package)
    return members


def _member(members, name):
    for package in members:
        if package.get("name") == name:
            return package
    return None


def _reachable(root_id, nodes, by_id):
    seen = set()
    names = set()
    missing = []
    stack = [root_id]
    while stack:
        pkg_id = stack.pop()
        if not pkg_id or pkg_id in seen:
            continue
        seen.add(pkg_id)
        package = by_id.get(pkg_id)
        if package is None:
            missing.append(pkg_id)
            continue
        names.add(package.get("name"))
        node = nodes.get(pkg_id)
        if node is None:
            missing.append(pkg_id)
            continue
        for dep in node.get("deps") or []:
            if _kind_entries(dep):
                stack.append(dep.get("pkg"))
    return names, missing, seen


def _normal_dep_names(member_id, nodes, by_id):
    node = nodes.get(member_id)
    if node is None:
        return None
    names = set()
    missing = []
    for dep in node.get("deps") or []:
        if not any(entry.get("kind") in NORMAL_KINDS for entry in _kind_entries(dep)):
            continue
        package = by_id.get(dep.get("pkg"))
        if package is None:
            missing.append(dep.get("pkg"))
            continue
        names.add(package.get("name"))
    return names, missing


def _missing_package_messages(missing):
    return ["resolve package id has no package metadata: %s" % pkg_id for pkg_id in missing]


def violations(metadata, *, tokio_allowed):
    by_id = _by_id(metadata)
    nodes = _nodes(metadata)
    members = _members(metadata, by_id)
    member_names = {package.get("name") for package in members}
    found = []

    for name in REQUIRED_MEMBERS:
        if name not in member_names:
            found.append("missing workspace member %s" % name)

    def require_normal(member_name, needed):
        member = _member(members, member_name)
        if member is None:
            return
        normal = _normal_dep_names(member.get("id"), nodes, by_id)
        if normal is None:
            found.append("resolve graph does not contain %s" % member.get("id"))
            return
        names, missing = normal
        found.extend(_missing_package_messages(missing))
        for name in needed:
            if name not in names:
                found.append("%s must depend on %s" % (member_name, name))

    require_normal("oxvert-eventbus", ["oxvert-core"])
    require_normal("oxvert", ["oxvert-core", "oxvert-eventbus"])

    def walk(package):
        if package.get("id") not in nodes:
            found.append("resolve graph does not contain %s" % package.get("id"))
            return set()
        names, missing, _seen = _reachable(package.get("id"), nodes, by_id)
        found.extend(_missing_package_messages(missing))
        return names

    core = _member(members, "oxvert-core")
    if core is not None:
        for name in walk(core):
            if name != "oxvert-core" and _forbidden(name):
                found.append("oxvert-core must not depend on %s" % name)

    if not tokio_allowed:
        for package in members:
            if "tokio" in walk(package):
                found.append("%s must not depend on tokio" % package.get("name"))
    else:
        found.extend(_tokio_feature_violations(members, nodes, by_id))

    return sorted(set(found))


def _tokio_feature_violations(members, nodes, by_id):
    found = []
    seen = set()
    for package in members:
        if package.get("id") not in nodes:
            continue
        _names, _missing, reached = _reachable(package.get("id"), nodes, by_id)
        for pkg_id in reached:
            if pkg_id in seen:
                continue
            reached_package = by_id.get(pkg_id)
            if reached_package is None or reached_package.get("name") != "tokio":
                continue
            seen.add(pkg_id)
            node = nodes.get(pkg_id) or {}
            extra = sorted(set(node.get("features") or []) - ALLOWED_TOKIO_FEATURES)
            if extra:
                found.append(
                    "tokio features must be a subset of rt and sync: %s" % ", ".join(extra)
                )
    return found


def main(argv):
    parser = argparse.ArgumentParser(description="Check OxVert crate boundaries.")
    parser.add_argument("--metadata", required=True)
    parser.add_argument("--rfc", required=True)
    args = parser.parse_args(argv)
    metadata = json.loads(Path(args.metadata).read_text())
    allowed = tokio_allowed_by_status(Path(args.rfc).read_text())
    found = violations(metadata, tokio_allowed=allowed)
    if found:
        for item in found:
            print("crate boundary check failed: %s" % item, file=sys.stderr)
        return 1
    print("crate boundaries ok")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

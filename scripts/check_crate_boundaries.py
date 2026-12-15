#!/usr/bin/env python3
"""Check the workspace dependency graph from cargo metadata.

Edges come from resolve.nodes and are followed by package id. Packages
that share a name stay separate. A rename in deps[].name is ignored.
"""

import argparse
import json
import re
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
ALLOWED_TOKIO_FEATURES = {"rt", "sync", "time"}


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
            enabled = set(node.get("features") or [])
            extra = sorted(enabled - ALLOWED_TOKIO_FEATURES)
            if extra:
                found.append(
                    "tokio features must be a subset of rt, sync, and time: %s" % ", ".join(extra)
                )
            # RFC-0100 needs all three: rt and sync for the reactor and
            # admission, time for deadline sleeps on a current-thread reactor.
            missing = sorted(ALLOWED_TOKIO_FEATURES - enabled)
            if missing:
                found.append("tokio must enable rt, sync, and time; missing: %s" % ", ".join(missing))
    return found


def _strip_comments(text):
    out = []
    i = 0
    in_str = False
    while i < len(text):
        char = text[i]
        if in_str:
            out.append(char)
            if char == "\\" and i + 1 < len(text):
                out.append(text[i + 1])
                i += 2
                continue
            if char == '"':
                in_str = False
            i += 1
            continue
        if char == "#":
            while i < len(text) and text[i] != "\n":
                i += 1
            continue
        if char == '"':
            in_str = True
        out.append(char)
        i += 1
    return "".join(out)


def _matching_paren(text, open_index):
    depth = 0
    i = open_index
    in_str = False
    while i < len(text):
        char = text[i]
        if in_str:
            if char == "\\" and i + 1 < len(text):
                i += 2
                continue
            if char == '"':
                in_str = False
            i += 1
            continue
        if char == '"':
            in_str = True
        elif char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
            if depth == 0:
                return i
        i += 1
    return None


def _expression(body, key):
    match = re.search(r"\b%s\s*=" % re.escape(key), body)
    if match is None:
        return None
    i = match.end()
    while i < len(body) and body[i] in " \t\r\n":
        i += 1
    start = i
    depth = 0
    in_str = False
    while i < len(body):
        char = body[i]
        if in_str:
            if char == "\\" and i + 1 < len(body):
                i += 2
                continue
            if char == '"':
                in_str = False
            i += 1
            continue
        if char == '"':
            in_str = True
        elif char in "([":
            depth += 1
        elif char in ")]":
            if depth == 0:
                break
            depth -= 1
        elif char == "," and depth == 0:
            break
        i += 1
    return body[start:i]


def _rust_rules(text):
    cleaned = _strip_comments(text)
    rules = []
    for match in re.finditer(r"\b(rust_library|rust_test|rust_binary)\s*\(", cleaned):
        open_index = match.end() - 1
        close_index = _matching_paren(cleaned, open_index)
        if close_index is None:
            continue
        body = cleaned[open_index + 1 : close_index]
        name_expr = _expression(body, "name")
        name_match = re.search(r'"([^"]+)"', name_expr or "")
        deps_expr = _expression(body, "deps") or ""
        labels = re.findall(r'"([^"]+)"', deps_expr)
        rules.append((match.group(1), name_match.group(1) if name_match else "", labels))
    return rules


def _label_crate(label):
    if label.startswith("@crates//:"):
        name = label.split(":", 1)[1]
        return re.sub(r"-\d+\.\d+\.\d+.*$", "", name)
    if label.startswith("//crates/"):
        rest = label[len("//crates/") :]
        return rest.split(":", 1)[0].split("/", 1)[0]
    return None


def bazel_violations(files, *, tokio_allowed):
    """Check deps written in BUILD.bazel, not only the Cargo resolve graph.

    `files` is a list of `(package_name, build_text)` for the three crates.
    """
    found = []
    by_package = {}
    for package, text in files:
        by_package[package] = _rust_rules(text)

    for package in REQUIRED_MEMBERS:
        rules = by_package.get(package)
        if rules is None:
            found.append("missing BUILD.bazel for %s" % package)
            continue
        labels = []
        library = None
        for rule, name, deps in rules:
            labels.extend(deps)
            if rule == "rust_library" and name == package:
                library = deps
        if library is None:
            found.append("BUILD.bazel for %s has no rust_library named %s" % (package, package))
            library = []
        crates = [crate for crate in (_label_crate(label) for label in labels) if crate]
        for crate in crates:
            if crate == "tokio" and not tokio_allowed:
                found.append("%s BUILD.bazel must not depend on tokio" % package)
            if package == "oxvert-core" and _forbidden(crate):
                found.append("oxvert-core BUILD.bazel must not depend on %s" % crate)
            elif package != "oxvert-core" and _forbidden(crate) and crate not in {
                "oxvert-core",
                "oxvert-eventbus",
            }:
                found.append("%s BUILD.bazel must not depend on %s" % (package, crate))
        library_crates = {
            crate for crate in (_label_crate(label) for label in library) if crate
        }
        if package == "oxvert-eventbus" and "oxvert-core" not in library_crates:
            found.append("oxvert-eventbus BUILD.bazel must depend on oxvert-core")
        if package == "oxvert":
            for needed in ("oxvert-core", "oxvert-eventbus"):
                if needed not in library_crates:
                    found.append("oxvert BUILD.bazel must depend on %s" % needed)
        if package == "oxvert-core":
            for crate in library_crates:
                if crate in {"oxvert", "oxvert-eventbus"}:
                    found.append("oxvert-core BUILD.bazel must not depend on %s" % crate)
    return sorted(set(found))


def main(argv):
    parser = argparse.ArgumentParser(description="Check OxVert crate boundaries.")
    parser.add_argument("--metadata", required=True)
    parser.add_argument("--rfc", required=True)
    parser.add_argument(
        "--build",
        action="append",
        default=[],
        help="BUILD.bazel path. The parent directory name is the crate.",
    )
    args = parser.parse_args(argv)
    metadata = json.loads(Path(args.metadata).read_text())
    allowed = tokio_allowed_by_status(Path(args.rfc).read_text())
    found = violations(metadata, tokio_allowed=allowed)
    if args.build:
        files = []
        for path in args.build:
            build = Path(path)
            files.append((build.parent.name, build.read_text()))
        found.extend(bazel_violations(files, tokio_allowed=allowed))
        found = sorted(set(found))
    if found:
        for item in found:
            print("crate boundary check failed: %s" % item, file=sys.stderr)
        return 1
    print("crate boundaries ok")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

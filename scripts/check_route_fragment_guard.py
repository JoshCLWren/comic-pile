#!/usr/bin/env python3
"""Resource-route policy guard for new action-shaped v2 routes (#5898).

This guard previously also policed bot-owned generated route artifacts
(`vercel.json`, the route inventory, generated rewrites, and the AGENTS.md
burndown block) on behalf of the scheduled regeneration workflow. That
machinery was deleted in #6752: `vercel.json` is an ordinary reviewed
source config with one static API catch-all, the catalogue is derived in
memory at check time, and no generated file needs protection from edits.

What remains is the unrelated protection worth keeping: a newly introduced
action-shaped v2 operation — including colon custom methods and
verb-suffixed paths — must carry a route-specific, owner-approved
``action-shaped-subpath`` exemption in the owning route fragment's
``aip_shapes_baseline`` array. Existing debt is never blocked retroactively;
only operations added relative to the merge base are judged.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
from typing import Final

type JsonObject = dict[str, object]

SOURCE_FRAGMENT_PREFIX: Final = "docs/api/route-fragments/"

# Resource-route policy (#5898): a new action-shaped v2 route is only allowed
# with an owner-approved, route-specific exemption in its owning fragment.
ACTION_EXEMPTION_REASON: Final = "action-shaped-subpath"
ACTION_VERBS: Final = frozenset(
    {
        "activate", "adopt", "apply", "approve", "archive", "batch", "browse",
        "callback", "cancel", "check", "compare", "confirm", "correct", "deactivate",
        "delete", "detect", "dismiss", "dispatch", "download", "export", "get",
        "import", "login", "logout", "merge", "offer", "override", "preview",
        "project", "promote", "publish", "reactivate", "refresh", "register",
        "reject", "reorder", "replace", "reset", "resolve", "restore", "retract",
        "retry", "revert", "search", "set", "switch", "sync", "undo", "unsnooze",
        "upload", "validate", "verify",
    }
)
ACTION_SEGMENT_SPLIT: Final = re.compile(r"[-_]+|(?<=[a-z0-9])(?=[A-Z])")


def is_source_fragment(path: str) -> bool:
    """Return whether ``path`` is a contributor-editable route source fragment.

    Args:
        path: Repository-relative path.

    Returns:
        True for ``docs/api/route-fragments/*.json`` files.
    """
    name = path.removeprefix(SOURCE_FRAGMENT_PREFIX)
    if "/" in name or not name.endswith(".json"):
        return False
    return path.startswith(SOURCE_FRAGMENT_PREFIX)


def is_action_shaped_route(path: str) -> bool:
    """Return whether a v2 path exposes an action instead of a resource.

    Args:
        path: Absolute operation path from a source fragment.

    Returns:
        True for action-shaped v2 paths; non-v2 and resource paths return False.
    """
    if not path.startswith("/api/v2/"):
        return False
    for segment in path.removeprefix("/api/v2/").split("/"):
        if not segment or (segment.startswith("{") and segment.endswith("}")):
            continue
        if ":" in segment:
            return True
        words = [word.lower() for word in ACTION_SEGMENT_SPLIT.split(segment) if word]
        if any(word in ACTION_VERBS for word in words):
            return True
    return False


def _json_object(value: object, source: str) -> JsonObject:
    """Validate and normalize one decoded JSON object."""
    if not isinstance(value, dict) or not all(isinstance(key, str) for key in value):
        raise ValueError(f"{source} must contain a JSON object")
    return {str(key): item for key, item in value.items()}


def _load_json_object(text: str, source: str) -> JsonObject:
    """Decode one JSON object, treating an absent revision file as empty."""
    if not text.strip():
        return {}
    return _json_object(json.loads(text), source)


def _operation_keys(text: str, source: str) -> set[tuple[str, str]]:
    """Read ``METHOD path`` keys from one source-fragment JSON document."""
    document = _load_json_object(text, source)
    operations = document.get("operations", [])
    if not isinstance(operations, list):
        raise ValueError(f"{source}.operations must be an array")
    result: set[tuple[str, str]] = set()
    for index, value in enumerate(operations):
        operation = _json_object(value, f"{source}.operations[{index}]")
        method = operation.get("method")
        path = operation.get("path")
        if not isinstance(method, str) or not isinstance(path, str):
            raise ValueError(f"{source}.operations[{index}] needs method and path strings")
        result.add((method.upper(), path))
    return result


def _fragment_action_exemptions(fragments: dict[str, str]) -> set[tuple[str, str]]:
    """Collect owner-approved action-route exemptions from route fragments."""
    result: set[tuple[str, str]] = set()
    for source, text in fragments.items():
        if not text.strip():
            continue
        document = _load_json_object(text, source)
        entries = document.get("aip_shapes_baseline", [])
        if not isinstance(entries, list):
            raise ValueError(f"{source}.aip_shapes_baseline must be an array")
        for index, value in enumerate(entries):
            entry = _json_object(value, f"{source}.aip_shapes_baseline[{index}]")
            method = entry.get("method")
            path = entry.get("path")
            owner = entry.get("owning_issue")
            reasons = entry.get("reason")
            if not isinstance(method, str) or not isinstance(path, str):
                raise ValueError(
                    f"{source}.aip_shapes_baseline[{index}] needs method and path strings"
                )
            if (
                type(owner) is int
                and owner > 0
                and isinstance(reasons, str)
                and ACTION_EXEMPTION_REASON in reasons.split(",")
            ):
                result.add((method.upper(), path))
    return result


def find_action_route_violations(
    base_fragments: dict[str, str],
    head_fragments: dict[str, str],
) -> list[str]:
    """Reject newly added action-shaped operations without an owned exemption.

    Args:
        base_fragments: Source path to JSON text at the merge base.
        head_fragments: Source path to JSON text at the proposed head. An
            exemption in ``aip_shapes_baseline`` must name a positive
            ``owning_issue`` and the ``action-shaped-subpath`` reason.

    Returns:
        Sorted, source-labelled violations. Pre-existing operations and real
        resource routes do not require exemptions.
    """
    base_operations: set[tuple[str, str]] = set()
    for source, text in base_fragments.items():
        base_operations.update(_operation_keys(text, source))
    exemptions = _fragment_action_exemptions(head_fragments)
    violations: set[str] = set()
    for source, text in head_fragments.items():
        for method, path in _operation_keys(text, source) - base_operations:
            if is_action_shaped_route(path) and (method, path) not in exemptions:
                violations.add(
                    f"{source}: {method} {path} is action-shaped and has no "
                    "owner-approved action-shaped-subpath exemption"
                )
    return sorted(violations)


def _text_at_revision(revision: str, path: str) -> str:
    """Read a file at a revision, returning empty text when it is absent."""
    present = _git_text("ls-tree", "--name-only", revision, "--", path).strip()
    return _git_text("show", f"{revision}:{path}") if present else ""


def _action_route_violations_for_refs(
    changed_files: list[str], base: str, head: str
) -> list[str]:
    """Compare changed fragments at the merge base and proposed head."""
    sources = sorted(path for path in changed_files if is_source_fragment(path))
    if not sources:
        return []
    merge_base = _git_text("merge-base", base, head).strip()
    base_fragments = {path: _text_at_revision(merge_base, path) for path in sources}
    head_fragments = {path: _text_at_revision(head, path) for path in sources}
    return find_action_route_violations(base_fragments, head_fragments)


def parse_args() -> argparse.Namespace:
    """Parse command-line arguments.

    Returns:
        Parsed arguments.
    """
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--base",
        default="origin/main",
        help="Base revision for the three-dot diff (default: origin/main).",
    )
    parser.add_argument(
        "--head",
        default="HEAD",
        help="Head revision for the three-dot diff (default: HEAD).",
    )
    return parser.parse_args()


def _git_text(*args: str) -> str:
    """Run a git command and return stdout as text.

    Args:
        *args: Arguments to ``git``.

    Returns:
        Stdout text.

    Raises:
        subprocess.CalledProcessError: When git fails.
    """
    return subprocess.check_output(
        ["git", *args], text=True, encoding="utf-8"
    )


def main() -> int:
    """Check a PR diff for unexempted new action-shaped routes.

    Returns:
        Process exit code: 0 when no violation, 1 on violation,
        2 when the diff cannot be computed.
    """
    args = parse_args()
    try:
        listing = _git_text("diff", "--name-only", f"{args.base}...{args.head}")
    except subprocess.CalledProcessError as exc:
        print(f"route fragment guard failed to compute diff: {exc}")
        return 2
    changed_files = [line.strip() for line in listing.splitlines() if line.strip()]
    try:
        action_violations = _action_route_violations_for_refs(
            changed_files, args.base, args.head
        )
    except (subprocess.CalledProcessError, ValueError) as exc:
        print(f"resource-route policy failed to inspect route fragments: {exc}")
        return 2
    if action_violations:
        print(
            "::error::New action-shaped v2 routes require a route-specific "
            "owner-approved exemption in the owning fragment's "
            "aip_shapes_baseline."
        )
        for violation in action_violations:
            print(f"  - {violation}")
        return 1
    print(
        "Route fragment guard passed: no unexempted new action-shaped routes "
        f"({len(changed_files)} changed file(s))."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

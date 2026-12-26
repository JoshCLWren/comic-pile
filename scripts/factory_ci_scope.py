#!/usr/bin/env python3
"""Strict path-only classifier for ComicPile's scoped CI.

``classify`` returns every area a change touches, and each CI job runs when
one of its areas is in that set. Any path outside the areas below makes the
whole answer ``full``, so doubt always runs everything.

Areas:

- ``factory``: factory infrastructure only. Alone it is the fast path.
- ``frontend``: ``frontend/`` except the generated API snapshot tree, whose
  drift guard is the Rust ingress job.
- ``rust``: ``native/`` and the ``api/`` entrypoint. Root workspace files
  (``Cargo.toml``/``Cargo.lock``/root ``build.rs``) are deliberately not here.
- ``guards``: ``docs/`` except ``docs/api/`` (its route fragments feed the
  route census), and ``.file-size-baseline/``. These add no job of their own:
  the quick guards that read them run for every change.
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

ALLOWED = tuple(re.compile(pattern) for pattern in (
    r"\.github/workflows/(?:factory-[\w.-]+|fixed-model-factory-[\w.-]+|free-model-factory-[\w.-]+|local-ollama-review)\.yml",
    r"\.github/scripts/(?:factory[_-][\w.-]+|free-model-factory-[\w.-]+|fixed-model-[\w.-]+|local_review_contract\.py)",
    r"\.github/actions/factory-[\w.-]+/[\w./-]+",
    r"\.github/factory-[\w.-]+\.json",
    r"scripts/factory-run",
    r"tests/test_factory_[\w.-]+\.py",
    r"docs/factory/[\w./-]+",
))

FULL = "full"


def _is_safe(path: str) -> bool:
    """Fail closed for empty, absolute, traversing or backslash paths."""
    return bool(path) and not path.startswith("/") and "\\" not in path \
        and ".." not in Path(path).parts


def factory_only(paths: list[str]) -> bool:
    """Fail closed for empty diffs, unexpected or unsafe paths."""
    return bool(paths) and all(
        _is_safe(path) and any(pattern.fullmatch(path) for pattern in ALLOWED)
        for path in paths
    )


def _area(path: str) -> str:
    """Return the CI area owning ``path``; ``full`` when no area owns it."""
    if any(pattern.fullmatch(path) for pattern in ALLOWED):
        return "factory"
    if path.startswith("frontend/src/generated/"):
        # Generated API snapshot tree is excluded from the frontend area;
        # its drift guard is the Rust ingress job.
        return FULL
    if path.startswith("docs/api/route-fragments/"):
        # Route fragment catalogs are cross-area guards; they force full CI.
        return FULL
    if path.startswith("docs/api/"):
        return "rust"
    if path.startswith("frontend/"):
        return "frontend"
    if path.startswith(("native/", "api/")):
        return "rust"
    if path.startswith(("docs/", ".file-size-baseline/")):
        return "guards"
    return FULL


def classify(paths: list[str]) -> frozenset[str]:
    """Return the areas a complete changed-path set touches.

    An empty set of paths, an unsafe path or a path no area owns yields
    ``{"full"}``. Renames expose both ends under ``--no-renames`` diffs, so a
    cross-area rename touches both areas.
    """
    if not paths or any(not _is_safe(path) for path in paths):
        return frozenset({FULL})
    areas = frozenset(_area(path) for path in paths)
    return frozenset({FULL}) if FULL in areas else areas


def main() -> int:
    """Read the authoritative git diff and print the areas, space separated."""
    if len(sys.argv) != 2:
        print("usage: factory_ci_scope.py <null-delimited-changed-paths>", file=sys.stderr)
        return 2
    data = Path(sys.argv[1]).read_bytes()
    paths = [value.decode("utf-8") for value in data.split(b"\0") if value]
    print(" ".join(sorted(classify(paths))))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

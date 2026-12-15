#!/usr/bin/env python3
"""Strict path-only classifier for ComicPile's scoped CI fast paths.

Unknown files, mixed-area diffs, application-config changes, secrets and
empty diffs use full CI. A prefix is not sufficient to classify changes
outside the exact areas below; any doubt fails open to the full suite.

Scopes (exactly one area per changed path, otherwise ``full``):

- ``factory_only``: factory infrastructure only (the original fast path).
- ``frontend_only``: every path under ``frontend/`` except the generated
  API snapshot tree, whose drift guard is the Rust ingress job.
- ``rust_only``: every path under ``native/`` or the ``api/`` entrypoint.
  Root workspace files (``Cargo.toml``/``Cargo.lock``/root ``build.rs``)
  are deliberately not in this scope and force full CI.
- ``docs_only``: every path under ``docs/`` except ``docs/api/``, whose
  route fragments feed the script-checks route census. ``docs/factory/``
  still classifies as ``factory_only`` via the factory patterns.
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


def _category(path: str) -> str | None:
    """Return the single CI scope area owning ``path``, else ``None``."""
    if any(pattern.fullmatch(path) for pattern in ALLOWED):
        return "factory_only"
    if path.startswith("frontend/src/generated/"):
        # The committed API snapshot is proven against Rust by rust-ingress;
        # a frontend-only diff must never be able to move it unchecked.
        return None
    if path.startswith("frontend/"):
        return "frontend_only"
    if path.startswith("native/") or path.startswith("api/"):
        return "rust_only"
    if path.startswith("docs/api/"):
        # Route fragments feed the derived route census in script-checks.
        return None
    if path.startswith("docs/"):
        return "docs_only"
    return None


def classify(paths: list[str]) -> str:
    """Classify a complete changed-path set into exactly one CI scope.

    Any unsafe path, unknown path, or mix of areas yields ``full`` so the
    unscoped suite runs. Renames expose both ends under ``--no-renames``
    diffs, so a cross-area rename always mixes areas and yields ``full``.
    """
    if not paths or any(not _is_safe(path) for path in paths):
        return FULL
    categories = {_category(path) for path in paths}
    if len(categories) == 1 and None not in categories:
        return categories.pop()
    return FULL


def main() -> int:
    """Read the authoritative git diff and print the scope classification."""
    if len(sys.argv) != 2:
        print("usage: factory_ci_scope.py <null-delimited-changed-paths>", file=sys.stderr)
        return 2
    data = Path(sys.argv[1]).read_bytes()
    paths = [value.decode("utf-8") for value in data.split(b"\0") if value]
    print(classify(paths))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

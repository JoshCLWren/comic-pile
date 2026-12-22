#!/usr/bin/env python3
"""Fail when dropped JSON columns are still referenced outside migrations (#7662).

The #7662 drop removed these columns:
  - reading_abandonment_operations.preview
  - delivery_records.metadata_json
  - issue_duplicate_reconciliations.details
  - issue_duplicate_reconciliations.undo_snapshot
  - release_sync_runs.failures
  - release_sync_runs.user_failures

Step-1 migrations and their tests are historical and excluded. This guard
catches stale code/SQL references before the drop migration runs.
"""
from __future__ import annotations

import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
SCAN = [ROOT / "native", ROOT / "scripts"]
SKIP_PARTS = {".git", "target"}
SKIP_PREFIXES = [
    ROOT / "native" / "migrate" / "migrations",
    ROOT / "native" / "migrate" / "tests",
]
SELF = pathlib.Path(__file__).resolve()

# Specific needles (not bare ambiguous words like "details"/"failures").
FORBIDDEN: list[tuple[str, str]] = [
    ("delivery_records.metadata_json", "delivery_records.metadata_json"),
    ("issue_duplicate_reconciliations.details", "issue_duplicate_reconciliations.details"),
    ("issue_duplicate_reconciliations.undo_snapshot", "issue_duplicate_reconciliations.undo_snapshot"),
    ("release_sync_runs.failures", "release_sync_runs.failures"),
    ("release_sync_runs.user_failures", "release_sync_runs.user_failures"),
    ("reading_abandonment_operations.preview", "reading_abandonment_operations.preview"),
    # Actual code patterns for the columns whose bare name is ambiguous.
    ("scope_json(&scope)", "abandonment preview dual-write (scope_json)"),
    ("fn scope_json(", "abandonment preview dual-write (scope_json)"),
    ("failures::text", "release_sync_runs.failures column ref"),
    ("user_failures::text", "release_sync_runs.user_failures column ref"),
    ("failures, user_failures", "release_sync_runs failures/user_failures column ref"),
    ("&failures,\n                &user_failures,", "release_sync_runs failures/user_failures param"),
]


def should_skip(path: pathlib.Path) -> bool:
    if path == SELF:
        return True
    if any(part in SKIP_PARTS for part in path.parts):
        return True
    return any(path.is_relative_to(prefix) for prefix in SKIP_PREFIXES)


def main() -> int:
    hits: list[str] = []
    for base in SCAN:
        if not base.exists():
            continue
        for path in sorted(base.rglob("*")):
            if not path.is_file() or should_skip(path):
                continue
            try:
                text = path.read_text(encoding="utf-8", errors="ignore")
            except OSError:
                continue
            for needle, label in FORBIDDEN:
                if needle in text:
                    for i, line in enumerate(text.splitlines(), 1):
                        if needle in line:
                            hits.append(f"{path.relative_to(ROOT)}:{i}: {label}")
                            break
    if hits:
        print("legacy JSON column references remain (#7662):", file=sys.stderr)
        for hit in hits:
            print(f"  {hit}", file=sys.stderr)
        return 1
    print("ok: no legacy JSON column references (#7662)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""Guard: no code references to dropped snapshots JSON columns (#7656).

The old dual-write columns `snapshots.session_state` and
`snapshots.thread_states` were removed by the #7656 drop migration. This check
fails if any file under native/ or scripts/ (excluding migrations) references
those old column names.

Allowed: the new typed tables/functions whose names contain these tokens
(`snapshot_thread_states` table, `snapshot_thread_states_json()` / 
`snapshot_session_state_json()` functions, etc.).
"""
from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SCAN_ROOTS = [ROOT / "native", ROOT / "scripts"]
EXCLUDE_PARTS = {"migrations"}
SELF = "check_no_legacy_snapshot_json_columns.py"

# The old column names.
TOKEN = re.compile(r"\b(thread_states|session_state)\b")

# If a line mentions the old token only as part of these new-table/function
# identifiers, it's not a reference to the old snapshots columns.
ALLOWED_FRAGMENTS = re.compile(
    r"snapshot_thread_states_json"
    r"|snapshot_session_state_json"
    r"|snapshot_thread_states\b"      # new table
    r"|snapshot_session_state\b"        # not a real thing, but defensive
    r"|snapshot_state_copy"
    r"|snapshot_state_sync"
    r"|snapshot_state_extras"
    r"|snapshot_state_keys"
    r"|snapshot_state_parse"
    r"|snapshot_state_check_ref"
    r"|snapshot_state_scalars"
    r"|snapshot_state_copy_thread"
    r"|snapshot_state_copy_issues"
    r"|snapshot_issue_entry_json"
    r"|snapshot_thread_entry_json"
    r"|snapshot_sessions\b"
    r"|snapshot_snoozes\b"
    r"|snapshot_queue_changes\b"
    r"|snapshot_blocked_changes\b"
    r"|snapshot_issue_states\b"
)


def is_allowed(line: str) -> bool:
    """Return True when every old-column token is inside an allowed identifier."""
    stripped = ALLOWED_FRAGMENTS.sub("", line)
    return TOKEN.search(stripped) is None


def main() -> int:
    bad: list[str] = []
    for root in SCAN_ROOTS:
        if not root.exists():
            continue
        for path in sorted(root.rglob("*")):
            if not path.is_file():
                continue
            rel = path.relative_to(ROOT)
            if any(part in EXCLUDE_PARTS for part in rel.parts):
                continue
            if path.name == SELF:
                continue
            try:
                text = path.read_text(encoding="utf-8")
            except UnicodeDecodeError:
                continue
            # Migration tests pinned to a schema version before the #7656 drop may
            # legitimately reference the old columns; they do not run the drop.
            if "pre-drop-snapshot-schema" in text[:500]:
                continue
            for i, line in enumerate(text.splitlines(), 1):
                if TOKEN.search(line) and not is_allowed(line):
                    bad.append(f"{rel}:{i}:{line}")
    if bad:
        print("legacy snapshot JSON column references found (forbidden after #7656):")
        for entry in bad:
            print(entry)
        print(f"\n{len(bad)} offending line(s).", file=sys.stderr)
        return 1
    print("ok: no legacy snapshot JSON column references outside migrations")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

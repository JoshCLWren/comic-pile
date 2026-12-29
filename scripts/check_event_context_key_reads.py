#!/usr/bin/env python3
"""Fail when non-test Rust source reads converted event-context keys from JSON.

Issue #7929 drops the last expression index over ``events.context``. After the
typed-column migrations, no production query may depend on a converted JSON key,
so a read like ``context->>'dice_command_key'`` means the code silently fell
back to the JSON column again.

Scope: ``native/roll-service/src`` Rust sources, excluding test files
(``*_tests.rs``, ``tests.rs``, and ``tests/`` dirs) and ``#[cfg(test)]`` items.
"""
from __future__ import annotations

import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parents[1]
SRC = ROOT / "native" / "roll-service" / "src"

# Converted keys that now live on typed events columns.
# "source" is the legacy JSON key; "event_source" is its typed column name.
CONVERTED_KEYS = (
    "dice_command_key",
    "issue_command_key",
    "roll_offer_key",
    "idempotency_key",
    "source",
    "event_source",
    "undone_by_snapshot_id",
    "undo_of_issue_read_operation",
)

# Matches a JSON text-key read: context->>'key'
READ_PATTERN = re.compile(
    r"context\s*->>\s*'(" + "|".join(CONVERTED_KEYS) + r")'"
)


def is_test_path(path: pathlib.Path) -> bool:
    """Whether *path* is test-only by Rust convention."""
    if path.name == "tests.rs" or path.name.endswith("_tests.rs"):
        return True
    return "tests" in path.parts


def non_test_lines(text: str) -> list[tuple[int, str]]:
    """Return ``(line_no, line)`` pairs outside ``#[cfg(test)]`` items."""
    out: list[tuple[int, str]] = []
    pending_cfg_test = False
    skip_depth: int | None = None
    depth = 0
    for line_no, line in enumerate(text.splitlines(), start=1):
        stripped = line.strip()
        opens = line.count("{")
        closes = line.count("}")
        if skip_depth is not None:
            depth += opens - closes
            if depth <= skip_depth:
                skip_depth = None
                pending_cfg_test = False
            continue
        if pending_cfg_test:
            # Attributes/blank lines between #[cfg(test)] and its item.
            if stripped.startswith("#[") or stripped == "":
                depth += opens - closes
                continue
            # A cfg(test) module: skip the whole block.
            if stripped.startswith("mod ") and "{" in stripped:
                skip_depth = depth
                depth += opens - closes
                if depth <= skip_depth:
                    skip_depth = None
                    pending_cfg_test = False
                continue
            # A cfg(test) non-module item: skip a braced block or one line.
            if "{" in stripped:
                skip_depth = depth
                depth += opens - closes
                if depth <= skip_depth:
                    skip_depth = None
                    pending_cfg_test = False
                continue
            pending_cfg_test = False
            depth += opens - closes
            continue
        if stripped == "#[cfg(test)]":
            pending_cfg_test = True
            continue
        depth += opens - closes
        out.append((line_no, line))
    return out


def main() -> int:
    """Scan non-test Rust sources and report converted-key JSON reads."""
    violations: list[str] = []
    for path in sorted(SRC.rglob("*.rs")):
        if is_test_path(path):
            continue
        for line_no, line in non_test_lines(path.read_text()):
            match = READ_PATTERN.search(line)
            if match:
                rel = path.relative_to(ROOT)
                violations.append(
                    f"{rel}:{line_no}: reads converted key {match.group(1)!r} "
                    "from events.context JSON; use the typed column instead"
                )

    if violations:
        print("event context JSON key reads found (use typed columns):")
        for violation in violations:
            print(f"  {violation}")
        return 1

    print("event context JSON key guard passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

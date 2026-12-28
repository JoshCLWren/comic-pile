#!/usr/bin/env python3
"""Fail on nondeterministic timing patterns in tests.

This guard is the enforcement half of the test-determinism burn-down filed
as #7150 (Rust elapsed-time assertions), #7151 (Rust sleep synchronization)
and #7152 (frontend real-timer sleeps). It bans the timing *calls* below in
test code so converted tests cannot regress; the conversions themselves
live in those issues.

Patterns (matched on comment-stripped lines):

* ``rust-sleep``: ``sleep(`` calls in Rust tests. The bare-call regex also
  covers ``tokio::time::sleep(``, ``thread::sleep(`` and
  ``std::thread::sleep(``, plus the bare form reached through
  ``use tokio::time::sleep`` imports (``pool_recovery.rs``).
* ``rust-elapsed``: ``.elapsed()`` calls in Rust tests. In test code an
  elapsed measurement exists only to assert on wall-clock duration, so the
  guard flags the measurement itself: this catches same-line
  ``assert!(started.elapsed() ...)`` forms and the multi-line ``assert!(``
  / ``let elapsed = started.elapsed();`` forms catalogued in #7150.
* ``fe-settimeout``: ``setTimeout(`` calls in frontend tests. Fake-timer
  APIs (``vi.useFakeTimers``, ``advanceTimersByTime``, ``runAllTimers``)
  are deterministic and are not matched.
* ``fe-date-now`` / ``fe-performance-now``: ``Date.now(`` /
  ``performance.now(`` wall-clock reads in frontend tests.
* ``fe-pauseat-running-clock``: a ``pauseAt(`` call in ``*.audit.ts`` whose
  argument computes its target from the running clock (``Date.now(``,
  ``performance.now(`` or zero-argument ``new Date()``). Pausing at a value
  read from a clock that is still moving races on slow runners.
* ``fe-waitfortimeout``: a ``waitForTimeout(`` call in ``*.audit.ts``
  (#7759). Screen tests wait for the state itself (``waitForState`` /
  ``waitForQuietState``) or release a gated mocked response; a fixed
  sleep fails on slow runners when the app is correct.
* ``fe-audit-real-sleep``: a real sleep in ``*.audit.ts`` (#7759): a bare
  ``setTimeout(`` call or an import from ``timers`` /
  ``timers/promises``. A mocked response is held with a gate that the
  test releases (``gateRollOffers`` / ``rollThroughHeldOffer``), and
  waiting time moves on the fake page clock (``page.clock.runFor``).
  ``test.setTimeout(`` (the Playwright test time limit) is not a hit.

Scopes: ``native/roll-service/tests/**`` plus the ``#[cfg(test)]`` test
modules in ``native/roll-service/src/db.rs`` (both test modules run to
end-of-file there today, so the region starts at the first ``mod tests``
boundary; production sleeps at ``db.rs`` backoff sites stay unscanned),
and ``frontend/src/**/*.test.{ts,tsx}``, plus ``frontend/src/**/*.audit.ts``
for ``fe-pauseat-running-clock``, ``fe-waitfortimeout`` and
``fe-audit-real-sleep``. Production ``src/**`` is out of
scope: backoff, deadline and logging code legitimately sleeps and reads
elapsed time. Other inline ``#[cfg(test)]`` modules under ``src/`` are a
documented v1 limitation, not scanned. String literals are not parsed,
so a pattern spelled inside a string would need an allowlist entry; block
and line comments are stripped because prose legitimately mentions these
calls. Numeric-literal culls (#7153, #7154) are not regex-enforceable
without flooding false positives; this guard covers the timing calls
that overlap them.

The allowlist below only shrinks. Every entry names one file, one
pattern, the exact current hit count, a tracking issue (#7150-#7154) and
a justification. New entries require an issue reference. A hit with no
entry, a count drift in either direction, or a stale entry with no hits
fails the guard, so finishing a burn-down forces the entry to shrink or
disappear in the same change.
"""

from __future__ import annotations

import argparse
import re
import sys
from collections import Counter
from dataclasses import dataclass
from pathlib import Path

RUST_TESTS_DIR = Path("native/roll-service/tests")
RUST_DB_FILE = Path("native/roll-service/src/db.rs")
FRONTEND_SRC_DIR = Path("frontend/src")

RUST_SLEEP = "rust-sleep"
RUST_ELAPSED = "rust-elapsed"
FE_SETTIMEOUT = "fe-settimeout"
FE_DATE_NOW = "fe-date-now"
FE_PERFORMANCE_NOW = "fe-performance-now"

RUST_SLEEP_RE = re.compile(r"\bsleep\s*\(")
RUST_ELAPSED_RE = re.compile(r"\.elapsed\s*\(\s*\)")
FE_SETTIMEOUT_RE = re.compile(r"\bsetTimeout\s*\(")
FE_DATE_NOW_RE = re.compile(r"\bDate\.now\s*\(")
FE_PERFORMANCE_NOW_RE = re.compile(r"\bperformance\.now\s*\(")

RUST_PATTERNS = ((RUST_SLEEP, RUST_SLEEP_RE), (RUST_ELAPSED, RUST_ELAPSED_RE))
FRONTEND_PATTERNS = (
    (FE_SETTIMEOUT, FE_SETTIMEOUT_RE),
    (FE_DATE_NOW, FE_DATE_NOW_RE),
    (FE_PERFORMANCE_NOW, FE_PERFORMANCE_NOW_RE),
)

FE_PAUSEAT_RUNNING_CLOCK = "fe-pauseat-running-clock"
FE_WAITFORTIMEOUT = "fe-waitfortimeout"
FE_WAITFORTIMEOUT_RE = re.compile(r"\bwaitForTimeout\s*\(")
FE_AUDIT_REAL_SLEEP = "fe-audit-real-sleep"
# A bare or global-object timer is a real sleep. Other member calls, such as
# `test.setTimeout`, are not.
FE_AUDIT_REAL_SLEEP_RE = re.compile(
    r"(?:(?<![.\w$])|(?<![\w$])(?:window|globalThis|self)\??\.)set(?:Timeout|Interval)\s*\("
    r"|['\"](?:node:)?timers(?:/promises)?['\"]"
)
AUDIT_PATTERNS = (
    (FE_WAITFORTIMEOUT, FE_WAITFORTIMEOUT_RE),
    (FE_AUDIT_REAL_SLEEP, FE_AUDIT_REAL_SLEEP_RE),
)
PAUSE_AT_CALL_RE = re.compile(r"\bpauseAt\s*\(")
RUNNING_CLOCK_RE = re.compile(
    r"(?:\bDate|\bperformance)\.now\s*\(|\bnew\s+Date\s*\(\s*\)"
)

CFG_TEST_RE = re.compile(r"#\[cfg\(test\)\]")
TEST_MOD_RE = re.compile(r"\bmod\s+\w*tests\w*\s*\{")


@dataclass(frozen=True)
class AllowEntry:
    """One shrinking allowlist row: file + pattern + exact hit count."""

    path: str
    pattern: str
    count: int
    issue: int
    justification: str


@dataclass(frozen=True)
class Hit:
    """One banned-pattern occurrence in a scanned test file."""

    path: str
    line: int
    pattern: str
    text: str


# Tracking issues: #7150 Rust elapsed, #7151 Rust sleep, #7152 frontend
# real timers. Counts are exact line hits today; any drift fails the guard.
ALLOWLIST: tuple[AllowEntry, ...] = ()


def string_quotes(path: str) -> str:
    """Return the string quote characters of the file's language.

    Rust uses ``'`` for lifetimes as well as characters, so only ``"`` opens a
    Rust string. TypeScript strings open with ``'``, ``"`` or a backtick.
    """
    return "\"" if path.endswith(".rs") else "'\"`"


def string_end(line: str, start: int) -> int:
    """Return the index after the string that opens at ``start``.

    A backslash escapes the next character. A string with no closing quote
    on this line runs to the end of the line.
    """
    quote = line[start]
    index = start + 1
    while index < len(line):
        if line[index] == "\\":
            index += 2
        elif line[index] == quote:
            return index + 1
        else:
            index += 1
    return len(line)


def strip_comments(lines: list[str], quotes: str = "") -> list[str]:
    """Blank out ``//`` and ``/* */`` comments, preserving line count.

    Nesting depth is tracked so Rust block comments behave; ``//`` after a
    ``:`` (as in ``https://`` inside a string) is not treated as a comment.
    A string that opens with one of ``quotes`` is kept as written and its
    contents never start a comment, so a glob such as ``'/assets/**'`` does
    not hide the code after it (#7759). Strings stay scanned for patterns.
    """
    result: list[str] = []
    depth = 0
    for line in lines:
        chars: list[str] = []
        index = 0
        while index < len(line):
            if depth:
                if line.startswith("/*", index):
                    depth += 1
                    chars.append("  ")
                    index += 2
                elif line.startswith("*/", index):
                    depth -= 1
                    chars.append("  ")
                    index += 2
                else:
                    chars.append(" ")
                    index += 1
                continue
            if line.startswith("/*", index):
                depth = 1
                chars.append("  ")
                index += 2
            elif line.startswith("//", index) and (index == 0 or line[index - 1] != ":"):
                chars.append(" " * (len(line) - index))
                index = len(line)
            elif line[index] in quotes:
                end = string_end(line, index)
                chars.append(line[index:end])
                index = end
            else:
                chars.append(line[index])
                index += 1
        result.append("".join(chars))
    return result


def db_test_region_start(lines: list[str]) -> int | None:
    """Return the 0-based index where ``db.rs`` test modules begin.

    The region starts at the first ``#[cfg(test)]`` line followed by a
    ``mod ...tests... {`` line and runs to end-of-file (both test modules
    in ``db.rs`` run to EOF today). Returns ``None`` when no clean
    boundary exists, in which case ``db.rs`` is not scanned.
    """
    for index, line in enumerate(lines):
        if not CFG_TEST_RE.search(line):
            continue
        for following in lines[index + 1 : index + 4]:
            if not following.strip():
                continue
            if TEST_MOD_RE.search(following):
                return index
            break
    return None


def scan_lines(
    path: str,
    lines: list[str],
    patterns: tuple[tuple[str, re.Pattern[str]], ...],
    start: int = 0,
) -> list[Hit]:
    """Return pattern hits in ``lines[start:]`` with 1-based positions."""
    hits: list[Hit] = []
    stripped = strip_comments(lines, string_quotes(path))
    for offset in range(start, len(lines)):
        for pattern, regex in patterns:
            if regex.search(stripped[offset]):
                hits.append(Hit(path, offset + 1, pattern, lines[offset].strip()[:120]))
    return hits


def call_argument(text: str, open_paren: int) -> str:
    """Return the text inside the call starting at ``open_paren``.

    Quotes are skipped so a parenthesis in a string argument does not close
    the call early. An unbalanced call runs to the end of the text so the
    scanner fails closed on partial code.
    """
    depth = 0
    quote: str | None = None
    escaped = False
    for index in range(open_paren, len(text)):
        char = text[index]
        if quote is not None:
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == quote:
                quote = None
        elif char in "'\"`":
            quote = char
        elif char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
            if depth == 0:
                return text[open_paren + 1 : index]
    return text[open_paren + 1 :]


def scan_pause_at_calls(path: str, lines: list[str]) -> list[Hit]:
    """Return hits where an audit ``pauseAt`` target reads a moving clock."""
    stripped = strip_comments(lines, string_quotes(path))
    text = "\n".join(stripped)
    hits: list[Hit] = []
    for match in PAUSE_AT_CALL_RE.finditer(text):
        argument = call_argument(text, match.end() - 1)
        if RUNNING_CLOCK_RE.search(argument):
            line = text.count("\n", 0, match.start()) + 1
            hits.append(
                Hit(path, line, FE_PAUSEAT_RUNNING_CLOCK, lines[line - 1].strip()[:120])
            )
    return hits


def read_lines(path: Path) -> list[str] | None:
    """Read a UTF-8 test file as lines, or ``None`` when unreadable/binary."""
    try:
        data = path.read_bytes()
    except OSError:
        return None
    if b"\0" in data:
        return None
    return data.decode("utf-8", errors="replace").splitlines()


def collect_hits(root: Path) -> list[Hit]:
    """Scan every in-scope test file under ``root`` and return all hits."""
    hits: list[Hit] = []
    tests_dir = root / RUST_TESTS_DIR
    if tests_dir.is_dir():
        for path in sorted(tests_dir.rglob("*.rs")):
            lines = read_lines(path)
            if lines is not None:
                rel = path.relative_to(root).as_posix()
                hits.extend(scan_lines(rel, lines, RUST_PATTERNS))
    db_path = root / RUST_DB_FILE
    db_lines = read_lines(db_path) if db_path.is_file() else None
    if db_lines is not None:
        start = db_test_region_start(db_lines)
        if start is not None:
            hits.extend(scan_lines(RUST_DB_FILE.as_posix(), db_lines, RUST_PATTERNS, start))
    frontend_dir = root / FRONTEND_SRC_DIR
    if frontend_dir.is_dir():
        candidates = sorted(frontend_dir.rglob("*.test.ts")) + sorted(
            frontend_dir.rglob("*.test.tsx")
        )
        for path in candidates:
            lines = read_lines(path)
            if lines is not None:
                rel = path.relative_to(root).as_posix()
                hits.extend(scan_lines(rel, lines, FRONTEND_PATTERNS))
        for path in sorted(frontend_dir.rglob("*.audit.ts")):
            lines = read_lines(path)
            if lines is not None:
                rel = path.relative_to(root).as_posix()
                hits.extend(scan_pause_at_calls(rel, lines))
                hits.extend(scan_lines(rel, lines, AUDIT_PATTERNS))
    return hits


def evaluate(hits: list[Hit], allowlist: tuple[AllowEntry, ...] = ALLOWLIST) -> list[str]:
    """Return failure lines for unallowlisted, drifted or stale entries."""
    entries = {(entry.path, entry.pattern): entry for entry in allowlist}
    counts: Counter[tuple[str, str]] = Counter((hit.path, hit.pattern) for hit in hits)
    failures: list[str] = []
    for hit in hits:
        entry = entries.get((hit.path, hit.pattern))
        if entry is None:
            failures.append(f"{hit.path}:{hit.line}: non-allowlisted {hit.pattern}: {hit.text}")
        elif counts[(hit.path, hit.pattern)] > entry.count:
            failures.append(
                f"{hit.path}:{hit.line}: {hit.pattern} exceeds allowlisted "
                f"count {entry.count} (#{entry.issue}): {hit.text}"
            )
    for (path, pattern), entry in sorted(entries.items()):
        found = counts.get((path, pattern), 0)
        if found == 0:
            failures.append(
                f"{path}: stale allowlist entry for {pattern} has no hits; "
                f"remove it (was #{entry.issue}: {entry.justification})"
            )
        elif found < entry.count:
            failures.append(
                f"{path}: {pattern} allowlisted count {entry.count} but only "
                f"{found} hit(s) remain; lower the entry (#{entry.issue})"
            )
    return failures


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    """Parse command-line arguments."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--root",
        default=".",
        help="Repository root to scan (default: current directory).",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    """Run the test-determinism guard against ``--root``."""
    args = parse_args(argv)
    root = Path(args.root).resolve()
    hits = collect_hits(root)
    failures = evaluate(hits)
    if failures:
        print("Nondeterministic test patterns detected:", file=sys.stderr)
        for failure in failures:
            print(failure, file=sys.stderr)
        print(
            f"{len(failures)} failure(s); {len(hits)} total hit(s) in scope. "
            "Fix the test deterministically, or shrink the allowlist in "
            "scripts/check_test_determinism.py (new entries need an issue).",
            file=sys.stderr,
        )
        return 1
    print(
        f"Test determinism guard passed: {len(hits)} allowlisted hit(s) in "
        f"{len(ALLOWLIST)} entries, 0 non-allowlisted."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

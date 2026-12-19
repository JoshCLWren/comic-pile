#!/usr/bin/env python3
"""Lint: source files stay at or under LIMIT lines, with a ratcheting baseline.

Files over the limit that predate the rule have one record each under
.file-size-baseline/, holding a cap. A file may never grow past its cap, and a
new file may never exceed LIMIT. Shrinking never fails: a stale-high cap is only
reported as a note. Caps are lowered (records deleted once a file is <= LIMIT)
by `--lower`, run outside PRs, so PRs never edit shared records.

Growth already present on FILE_SIZE_BASE_REF (default origin/main) or
FILE_SIZE_MAIN_REF (current main branch tip) is upstream, not PR growth;
anything beyond that size still fails. FILE_SIZE_MAIN_REF is used to handle
stale PR base refs when main has grown since the PR was created.
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
from collections.abc import Iterable, Mapping
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LIMIT = 500
BASELINE_DIR = ".file-size-baseline"
SUFFIXES = (".rs", ".ts", ".tsx", ".js", ".mjs", ".py", ".sql", ".css")
EXCLUDED_PREFIXES = (
    "frontend/src/generated/",
    "native/contracts/",
    "native/migrate/migrations/",
    "tests/fixtures/",
    "native/roll-service/tests/fixtures/schema/",
    f"{BASELINE_DIR}/",
)
EXCLUDED_PARTS = frozenset(
    {"node_modules", "vendor", "dist", "target", "build", ".venv", "__pycache__", ".git"}
)
EXCLUDED_NAMES = ("package-lock.json", "pnpm-lock.yaml", "Cargo.lock", "uv.lock")


def record_name(path: str) -> str:
    """Baseline record filename for a source path."""
    return path.replace("/", "__") + ".txt"


def is_counted(path: str) -> bool:
    """Whether the path is a source file subject to the limit."""
    if not path.endswith(SUFFIXES) or path.endswith(".openapi.json"):
        return False
    if path.startswith(EXCLUDED_PREFIXES) or path.rsplit("/", 1)[-1] in EXCLUDED_NAMES:
        return False
    return not EXCLUDED_PARTS.intersection(path.split("/"))


def listed_files(root: Path) -> list[str]:
    """Repository files, tracked or untracked-but-not-ignored."""
    if (root / ".git").exists():
        out = subprocess.run(
            ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
            cwd=root,
            capture_output=True,
            text=True,
            check=True,
        ).stdout
        return [p for p in out.split("\0") if p]
    return [p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file()]


def sizes(root: Path = ROOT) -> dict[str, int]:
    """Map each counted path to its line count."""
    found: dict[str, int] = {}
    for path in listed_files(root):
        target = root / path
        if is_counted(path) and target.is_file():
            found[path] = len(target.read_bytes().decode("utf-8", "replace").splitlines())
    return found


def read_baseline(root: Path = ROOT) -> dict[str, int]:
    """Map path -> cap from the records (line 1: path, line 2: cap)."""
    baseline: dict[str, int] = {}
    directory = root / BASELINE_DIR
    if not directory.is_dir():
        return baseline
    for record in sorted(directory.glob("*.txt")):
        path, _, cap = record.read_text().partition("\n")
        baseline[path.strip()] = int(cap.strip())
    return baseline


def base_line_counts(root: Path, ref: str, paths: Iterable[str]) -> dict[str, int]:
    """Line counts of baselined files on the base branch.

    A PR must merge the base branch, so growth that already landed there is not
    attributable to the PR. The reference is resolved once; an unavailable
    reference fails closed because skipping it would silently drop the ratchet.
    """
    if not (root / ".git").exists():
        return {}
    resolved = subprocess.run(
        ["git", "-C", str(root), "rev-parse", "--verify", "--quiet", ref],
        capture_output=True,
        check=False,
    )
    if resolved.returncode != 0:
        raise SystemExit(
            f"file-size ratchet: cannot resolve ref {ref!r}; fetch the ref or "
            "set FILE_SIZE_BASE_REF/FILE_SIZE_MAIN_REF to a valid commit"
        )
    counts: dict[str, int] = {}
    for path in paths:
        shown = subprocess.run(
            ["git", "-C", str(root), "show", f"{ref}:{path}"],
            capture_output=True,
            check=False,
        )
        if shown.returncode == 0:
            counts[path] = len(shown.stdout.decode("utf-8", "replace").splitlines())
    return counts


def problems(
    found: Mapping[str, int],
    baseline: Mapping[str, int],
    base: Mapping[str, int] | None = None,
    main: Mapping[str, int] | None = None,
) -> list[str]:
    """Describe every violation of the limit and the baseline ratchet.

    Args:
        found: Current file sizes in the working tree.
        baseline: Recorded caps from .file-size-baseline/.
        base: Sizes at the PR base SHA (for PR-specific growth comparison).
        main: Sizes at current main branch (for upstream growth accounting).

    The cap for a file is max(baseline, base, main). This ensures:
    - PR growth beyond its own baseline/main is detected
    - Growth already on main (even if baseline is stale) is not attributed to the PR
    - New files over LIMIT fail regardless of base/main growth
    """
    upstream = base or {}
    upstream_main = main or {}
    out: list[str] = []
    for path, lines in sorted(found.items()):
        if lines <= LIMIT:
            continue
        if path in baseline:
            cap = max(baseline[path], upstream.get(path, 0), upstream_main.get(path, 0))
            if lines > cap:
                out.append(f"{path}: {lines} lines, grew past its baseline of {cap}; split it")
        else:
            out.append(f"{path}: {lines} lines, over the {LIMIT}-line limit; split it")
    return out


def stale_notes(found: Mapping[str, int], baseline: Mapping[str, int]) -> list[str]:
    """Informational notes for caps that could be lowered or deleted."""
    notes: list[str] = []
    for path, recorded in sorted(baseline.items()):
        lines = found.get(path, 0)
        record = f"{BASELINE_DIR}/{record_name(path)}"
        if lines <= LIMIT:
            notes.append(f"note: {path} is now {lines} lines; {record} can be deleted")
        elif lines < recorded:
            notes.append(f"note: {path} shrank to {lines} lines; {record} can be lowered")
    return notes


def lower_baseline(root: Path = ROOT) -> list[str]:
    """Lower stale caps and delete records for files now <= LIMIT; return changed records."""
    found = sizes(root)
    changed: list[str] = []
    for path, recorded in read_baseline(root).items():
        record = root / BASELINE_DIR / record_name(path)
        lines = found.get(path, 0)
        if lines <= LIMIT:
            record.unlink()
            changed.append(record.name)
        elif lines < recorded:
            record.write_text(f"{path}\n{lines}\n")
            changed.append(record.name)
    return sorted(changed)


def write_baseline(root: Path = ROOT) -> None:
    """Rewrite all records to current sizes (bootstrap only)."""
    found = sizes(root)
    directory = root / BASELINE_DIR
    directory.mkdir(exist_ok=True)
    keep = {record_name(p) for p, n in found.items() if n > LIMIT}
    for stale in directory.glob("*.txt"):
        if stale.name not in keep:
            stale.unlink()
    for path, lines in found.items():
        if lines > LIMIT:
            (directory / record_name(path)).write_text(f"{path}\n{lines}\n")


def main(argv: list[str] | None = None) -> int:
    """Run the check; return the process exit code."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument(
        "--rebaseline",
        action="store_true",
        help="rewrite records to current sizes (only for one-off bootstrap)",
    )
    parser.add_argument(
        "--lower",
        action="store_true",
        help="lower stale caps and delete records for files now <= the limit",
    )
    args = parser.parse_args(argv)
    if args.lower:
        for name in lower_baseline(args.root):
            print(f"updated {BASELINE_DIR}/{name}")
        return 0
    if args.rebaseline:
        write_baseline(args.root)
        return 0
    baseline = read_baseline(args.root)
    base = base_line_counts(
        args.root, os.environ.get("FILE_SIZE_BASE_REF", "origin/main"), baseline
    )
    main_ref = os.environ.get("FILE_SIZE_MAIN_REF")
    main_counts = base_line_counts(args.root, main_ref, baseline) if main_ref else None
    current = sizes(args.root)
    for note in stale_notes(current, baseline):
        print(note)
    found = problems(current, baseline, base, main_counts)
    for line in found:
        print(line, file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    raise SystemExit(main())

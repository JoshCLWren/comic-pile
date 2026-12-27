#!/usr/bin/env python3
"""Select and run the repository verification gates for changed files.

This is the executable form of the former prose command lists in ``AGENTS.md``.
It inspects the working tree (or a base revision) and runs only the gates that
apply, so an agent does not have to remember which commands belong to which
language. ``--dry-run`` prints the selected commands without running them.
"""

from __future__ import annotations

import argparse
import shlex
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Final

ROOT: Final = Path(__file__).resolve().parents[1]
PYTHON_SUFFIXES: Final = (".py",)
RUST_SUFFIXES: Final = (".rs",)
FRONTEND_PREFIXES: Final = ("frontend/",)
PYTHON_PREFIXES: Final = ("scripts/", "tests/", ".github/scripts/")
RUST_PREFIXES: Final = ("native/",)
DOC_SUFFIXES: Final = (".md",)
# Paths the CI "Anti-slop lint" job (oxlint) can fail on: any JS/TS source plus
# the lint config and the repo plugin that defines its rules.
ANTI_SLOP_SUFFIXES: Final = (".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs")
ANTI_SLOP_PATHS: Final = (".oxlintrc.json", "tools/oxlint/")
ANTI_SLOP_COMMAND: Final = ("pnpm", "run", "lint:anti-slop")


@dataclass(frozen=True)
class Group:
    """A language/area and the gate commands that apply to it."""

    name: str
    commands: tuple[tuple[str, ...], ...]


def _which(tool: str) -> str:
    """Prefer the repository virtualenv for Python tools.

    Args:
        tool: Executable name.

    Returns:
        Path to the executable or the bare name when the venv copy is absent.
    """
    candidate = ROOT / ".venv" / "bin" / tool
    return str(candidate) if candidate.is_file() else tool


def classify(path: str) -> set[str]:
    """Classify one changed path into verification groups.

    Args:
        path: Repository-relative path.

    Returns:
        Set containing any of ``python``, ``rust``, ``frontend``, ``docs``,
        ``anti-slop``.
    """
    groups: set[str] = set()
    if path.endswith(PYTHON_SUFFIXES) or path.startswith(PYTHON_PREFIXES):
        groups.add("python")
    if path.endswith(RUST_SUFFIXES) or path.startswith(RUST_PREFIXES):
        groups.add("rust")
    if path.startswith(FRONTEND_PREFIXES):
        groups.add("frontend")
    if path.endswith(DOC_SUFFIXES):
        groups.add("docs")
    if path.endswith(ANTI_SLOP_SUFFIXES) or path.startswith(ANTI_SLOP_PATHS):
        groups.add("anti-slop")
    return groups


def groups_for(changed: list[str]) -> list[Group]:
    """Return the gate commands required for a set of changed paths.

    Args:
        changed: Repository-relative changed paths.

    Returns:
        Ordered gate groups; always includes the shared repository checks.
    """
    selected: set[str] = set()
    for path in changed:
        selected |= classify(path)
    groups: list[Group] = [
        Group(
            "shared",
            (
                ("python3", "scripts/check_file_size.py"),
                ("python3", "scripts/check_agent_context.py"),
                ("python3", "scripts/check_test_determinism.py"),
            ),
        )
    ]
    if "python" in selected:
        groups.append(
            Group(
                "python",
                (
                    (_which("ruff"), "check", "."),
                    (_which("ty"), "check", "--error-on-warning"),
                    ("bash", "scripts/lint.sh"),
                ),
            )
        )
    if "rust" in selected:
        groups.append(
            Group(
                "rust",
                (
                    ("cargo", "fmt", "--all", "--check"),
                    ("bash", "scripts/check-rust-factory-prepush.sh"),
                ),
            )
        )
    if "frontend" in selected:
        groups.append(
            Group(
                "frontend",
                (
                    ANTI_SLOP_COMMAND,
                    ("pnpm", "--dir", "frontend", "run", "lint"),
                    ("pnpm", "--dir", "frontend", "run", "typecheck"),
                    ("pnpm", "--dir", "frontend", "run", "build"),
                ),
            )
        )
    elif "anti-slop" in selected:
        # JS/TS outside frontend/ (for example scripts/*.mjs) is still linted
        # by the CI Anti-slop job, so run the same command here.
        groups.append(Group("anti-slop", (ANTI_SLOP_COMMAND,)))
    return groups


def changed_paths(staged: bool, base: str) -> list[str]:
    """Return changed paths from git.

    Args:
        staged: Use the staged index instead of a revision diff.
        base: Base revision for the three-dot diff.

    Returns:
        Sorted repository-relative paths. Empty when git cannot answer.
    """
    if staged:
        args = ["diff", "--name-only", "--cached"]
    else:
        args = ["diff", "--name-only", f"{base}...HEAD"]
    try:
        output = subprocess.check_output(
            ["git", "-C", str(ROOT), *args], text=True, stderr=subprocess.PIPE
        )
    except (OSError, subprocess.CalledProcessError):
        return []
    paths = {line.strip() for line in output.splitlines() if line.strip()}
    if not staged:
        for extra in (["diff", "--name-only"], ["diff", "--name-only", "--cached"]):
            try:
                output = subprocess.check_output(
                    ["git", "-C", str(ROOT), *extra], text=True, stderr=subprocess.PIPE
                )
            except (OSError, subprocess.CalledProcessError):
                continue
            paths.update(line.strip() for line in output.splitlines() if line.strip())
    return sorted(paths)


def main(argv: list[str] | None = None) -> int:
    """Run the selected gates.

    Args:
        argv: Command-line arguments.

    Returns:
        Process exit status.
    """
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--staged", action="store_true", help="Inspect staged files.")
    parser.add_argument(
        "--base",
        default="origin/main",
        help="Base revision for the diff (default: origin/main).",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Print the selected commands without running them.",
    )
    args = parser.parse_args(argv)

    changed = changed_paths(args.staged, args.base)
    if not changed:
        print(
            "No changed files detected. Pass --staged or --base, or run the gates "
            "for the language you edited."
        )
        return 0

    groups = groups_for(changed)
    for group in groups:
        print(f"# {group.name}")
        for command in group.commands:
            print("  " + shlex.join(command))
    if args.dry_run:
        return 0

    for group in groups:
        for command in group.commands:
            print(f"\n$ {shlex.join(command)}", flush=True)
            result = subprocess.run(command, cwd=ROOT, check=False)
            if result.returncode != 0:
                print(
                    f"\nGate failed: {shlex.join(command)}",
                    flush=True,
                )
                return result.returncode
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

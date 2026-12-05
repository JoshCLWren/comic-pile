#!/usr/bin/env python3
"""Enforce the structure, size and non-duplication of agent-facing instructions.

The repository keeps a small, machine-checked budget for text that agents load
before doing work (root instructions, scoped instructions, skills and prompts).
This checker replaces prose that restated the same rules in several documents:

* every agent-facing file stays inside its byte and line budget
  (``scripts/agent_context_budget.json``);
* every skill has valid front-matter whose name matches its directory;
* no long instruction sentence is duplicated verbatim in another agent file or
  in ``.greptile/config.json`` (single source of truth);
* frozen changelog paths are rejected when a base revision is provided.

Run ``--report`` to print the inventory used by the context audit.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Final

ROOT: Final = Path(__file__).resolve().parents[1]
BUDGET_PATH: Final = "scripts/agent_context_budget.json"
GREPTILE_PATH: Final = ".greptile/config.json"
FROZEN_CHANGELOG_PATHS: Final = ("docs/changelog.md", "docs/changelog.d/")
MIN_DUPLICATE_CHARS: Final = 80
SKILL_FILENAME: Final = "SKILL.md"
FRONTMATTER_RE = re.compile(r"\A---\n(.*?)\n---\n", re.DOTALL)
SENTENCE_SPLIT_RE = re.compile(r"(?<=[.!?])\s+|\n{2,}")
LIST_MARKER_RE = re.compile(r"^\s*(?:[-*+]|\d+\.)\s+", re.MULTILINE)
WHITESPACE_RE = re.compile(r"\s+")


@dataclass(frozen=True)
class BudgetEntry:
    """One agent-facing file and its size budget."""

    path: str
    max_bytes: int
    max_lines: int
    role: str


def load_budget(root: Path = ROOT) -> dict[str, BudgetEntry]:
    """Load the agent-context budget file.

    Args:
        root: Repository root.

    Returns:
        Mapping of repository-relative path to its budget entry.

    Raises:
        ValueError: When the budget file is missing or malformed.
    """
    budget_file = root / BUDGET_PATH
    raw = json.loads(budget_file.read_text(encoding="utf-8"))
    files = raw.get("files")
    if not isinstance(files, dict) or not files:
        raise ValueError(f"{BUDGET_PATH} must define a non-empty 'files' object")
    entries: dict[str, BudgetEntry] = {}
    for path, value in files.items():
        if not isinstance(path, str) or not isinstance(value, dict):
            raise ValueError(f"invalid budget entry for {path!r}")
        entries[path] = BudgetEntry(
            path=path,
            max_bytes=int(value["max_bytes"]),
            max_lines=int(value["max_lines"]),
            role=str(value.get("role", "unspecified")),
        )
    return entries


def agent_files(budget: dict[str, BudgetEntry], root: Path = ROOT) -> list[str]:
    """Return agent-facing files that currently exist on disk.

    Args:
        budget: Loaded budget entries.
        root: Repository root.

    Returns:
        Sorted repository-relative paths.
    """
    return sorted(path for path in budget if (root / path).is_file())


def check_budgets(budget: dict[str, BudgetEntry], root: Path = ROOT) -> list[str]:
    """Check byte and line budgets for every agent-facing file.

    Args:
        budget: Loaded budget entries.
        root: Repository root.

    Returns:
        Human-readable violations; empty when everything is within budget.
    """
    errors: list[str] = []
    for path in agent_files(budget, root):
        entry = budget[path]
        text = (root / path).read_text(encoding="utf-8")
        byte_count = len(text.encode("utf-8"))
        line_count = text.count("\n") + (0 if text.endswith("\n") else 1)
        if byte_count > entry.max_bytes:
            errors.append(
                f"{path}: {byte_count} bytes exceeds the {entry.max_bytes}-byte budget "
                "(move enforcement into code or delete duplication)"
            )
        if line_count > entry.max_lines:
            errors.append(
                f"{path}: {line_count} lines exceeds the {entry.max_lines}-line budget"
            )
    return errors


def _parse_frontmatter(text: str) -> dict[str, str]:
    """Parse the simple ``key: value`` skill front-matter used in this repo.

    Args:
        text: Skill file content.

    Returns:
        Front-matter keys mapped to unquoted values; empty when absent.
    """
    match = FRONTMATTER_RE.match(text)
    if match is None:
        return {}
    result: dict[str, str] = {}
    for line in match.group(1).splitlines():
        if ":" not in line or line.startswith((" ", "\t")):
            continue
        key, _, value = line.partition(":")
        result[key.strip()] = value.strip().strip("'\"")
    return result


def check_skills(budget: dict[str, BudgetEntry], root: Path = ROOT) -> list[str]:
    """Validate skill front-matter and name/directory agreement.

    Args:
        budget: Loaded budget entries.
        root: Repository root.

    Returns:
        Human-readable violations.
    """
    errors: list[str] = []
    for path in agent_files(budget, root):
        if Path(path).name != SKILL_FILENAME:
            continue
        text = (root / path).read_text(encoding="utf-8")
        frontmatter = _parse_frontmatter(text)
        expected_name = Path(path).parent.name
        name = frontmatter.get("name", "")
        description = frontmatter.get("description", "")
        if name != expected_name:
            errors.append(
                f"{path}: front-matter name {name!r} must match directory {expected_name!r}"
            )
        if not description:
            errors.append(f"{path}: front-matter description is required")
        elif len(description) > 600:
            errors.append(
                f"{path}: description is {len(description)} chars; keep it under 600"
            )
    return errors


def _normalized(text: str) -> str:
    """Collapse whitespace and list markers for duplicate comparison."""
    return WHITESPACE_RE.sub(" ", LIST_MARKER_RE.sub("", text)).strip().casefold()


def _long_sentences(text: str, minimum: int = MIN_DUPLICATE_CHARS) -> list[str]:
    """Return normalized prose units long enough to be a real duplication."""
    sentences: list[str] = []
    for chunk in SENTENCE_SPLIT_RE.split(text):
        normalized = _normalized(chunk)
        if len(normalized) >= minimum:
            sentences.append(normalized)
    return sentences


def find_duplicated_prose(
    budget: dict[str, BudgetEntry], root: Path = ROOT
) -> list[str]:
    """Find long instruction sentences duplicated across agent-facing files.

    ``.greptile/config.json`` is the canonical source for review rules; copying
    its rule text into an instruction file is duplication that drifts. The same
    applies to one instruction file repeating another verbatim.

    Args:
        budget: Loaded budget entries.
        root: Repository root.

    Returns:
        Human-readable duplication violations.
    """
    errors: list[str] = []
    seen: dict[str, str] = {}
    for path in agent_files(budget, root):
        for sentence in _long_sentences((root / path).read_text(encoding="utf-8")):
            previous = seen.get(sentence)
            if previous is not None and previous != path:
                errors.append(f"{path}: duplicates a sentence from {previous}")
            else:
                seen.setdefault(sentence, path)

    greptile = root / GREPTILE_PATH
    if greptile.is_file() and "AGENTS.md" in budget:
        rules = json.loads(greptile.read_text(encoding="utf-8")).get("rules", [])
        rule_text = _normalized(
            " ".join(str(rule.get("rule", "")) for rule in rules if isinstance(rule, dict))
        )
        agents_text = (root / "AGENTS.md").read_text(encoding="utf-8")
        for sentence in _long_sentences(agents_text):
            if sentence in rule_text:
                errors.append(
                    "AGENTS.md: duplicates a rule from .greptile/config.json; "
                    "link to that file instead"
                )
    return errors


def check_changelog_freeze(base: str | None, root: Path = ROOT) -> list[str]:
    """Reject changed frozen changelog paths against a base revision.

    Args:
        base: Git revision to diff against, or ``None`` to skip the check.
        root: Repository root.

    Returns:
        Human-readable violations.
    """
    if not base:
        return []
    try:
        listing = subprocess.check_output(
            ["git", "-C", str(root), "diff", "--name-only", f"{base}...HEAD"],
            text=True,
            stderr=subprocess.PIPE,
        )
    except (OSError, subprocess.CalledProcessError) as exc:
        return [f"could not diff against {base}: {exc}"]
    changed = [line.strip() for line in listing.splitlines() if line.strip()]
    errors: list[str] = []
    for path in changed:
        if path == "docs/changelog.md" or path.startswith("docs/changelog.d/"):
            errors.append(
                f"{path}: frozen changelog provenance; release notes are published "
                "post-merge by the release writer"
            )
    return errors


def collect_errors(base: str | None = None, root: Path = ROOT) -> list[str]:
    """Run every agent-context check.

    Args:
        base: Optional git base revision for the frozen-changelog check.
        root: Repository root.

    Returns:
        Sorted human-readable violations.
    """
    budget = load_budget(root)
    return sorted(
        {
            *check_budgets(budget, root),
            *check_skills(budget, root),
            *find_duplicated_prose(budget, root),
            *check_changelog_freeze(base, root),
        }
    )


def render_report(budget: dict[str, BudgetEntry], root: Path = ROOT) -> str:
    """Render the agent-facing inventory as Markdown.

    Args:
        budget: Loaded budget entries.
        root: Repository root.

    Returns:
        Markdown table with byte/line size and role.
    """
    lines = [
        "| File | Bytes | Lines | Role |",
        "| --- | ---: | ---: | --- |",
    ]
    for path in agent_files(budget, root):
        entry = budget[path]
        text = (root / path).read_text(encoding="utf-8")
        byte_count = len(text.encode("utf-8"))
        line_count = text.count("\n") + (0 if text.endswith("\n") else 1)
        lines.append(
            f"| `{path}` | {byte_count} | {line_count} | {entry.role} |"
        )
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    """Run the agent-context checks.

    Args:
        argv: Command-line arguments.

    Returns:
        Process exit status.
    """
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--base",
        help="Git base revision for the frozen-changelog diff (for example origin/main).",
    )
    parser.add_argument(
        "--report",
        action="store_true",
        help="Print the agent-facing inventory instead of failing on budgets.",
    )
    args = parser.parse_args(argv)
    budget = load_budget()
    if args.report:
        print(render_report(budget), end="")
        return 0
    errors = collect_errors(args.base)
    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        return 1
    print(f"Agent instructions within budget ({len(agent_files(budget))} files).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

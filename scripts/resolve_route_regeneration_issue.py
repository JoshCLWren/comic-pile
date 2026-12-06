#!/usr/bin/env python3
"""Pick a valid, open issue for a bot route-regeneration PR to reference (#5967).

The regeneration workflow used to hardcode a deleted issue, which stranded
generated PRs in the issue-driven factory. This resolver walks recent commits on
main, collects ``#N`` references from commit messages and from the bodies of
the pull requests that landed them, and returns the first reference that is an
open, same-repository issue (not a pull request, not closed).

``--pr-body`` validates the body of an existing regeneration PR from stdin
instead, so the workflow never refreshes a PR whose issue reference went
missing, closed, or pointed at another repository.

When no such issue exists the script exits non-zero and prints the blocker; the
workflow must then report it instead of publishing an orphan PR or inventing a
ticket. The PR body uses ``Refs`` only, so merging never closes the issue.

Usage: resolve_route_regeneration_issue.py [--limit N] [--pr-body]
Environment: GITHUB_REPOSITORY, GH_TOKEN (read by ``gh``).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from collections.abc import Callable, Iterable
from urllib.parse import urlparse

Gh = Callable[[str], object | None]

# Matches "#123" but not "org/repo#123" or "abc#123", so cross-repository
# references are never treated as same-repository issues.
REFERENCE = re.compile(r"(?<![\w/])#(\d+)\b")
DEFAULT_LIMIT = 20


def gh_api(path: str) -> object | None:
    """GET a GitHub REST path through ``gh``; None for 404/410 (deleted/missing)."""
    result = subprocess.run(
        ["gh", "api", path],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode == 0:
        return json.loads(result.stdout)
    detail = result.stderr + result.stdout
    if re.search(r"HTTP (404|410)", detail):
        return None
    raise RuntimeError(f"gh api {path} failed: {detail.strip()}")


def references(text: str | None) -> list[int]:
    """Distinct issue numbers mentioned in ``text``, in order of appearance."""
    seen: list[int] = []
    for match in REFERENCE.finditer(text or ""):
        number = int(match.group(1))
        if number not in seen:
            seen.append(number)
    return seen


def is_open_issue(repo: str, number: int, gh: Gh) -> bool:
    """True only for an existing, open issue in this repository.

    A transferred issue's old URL redirects to its new repository and ``gh``
    follows redirects, so the payload's own identity is checked rather than
    trusting the requested number.
    """
    issue = gh(f"repos/{repo}/issues/{number}")
    if not isinstance(issue, dict):
        return False  # deleted (410), missing (404) or malformed
    if "pull_request" in issue:
        return False
    if issue.get("number") != number:
        return False
    if issue.get("state") != "open":
        return False
    repository_url = issue.get("repository_url")
    if not isinstance(repository_url, str):
        return False
    path = urlparse(repository_url).path.rstrip("/")
    return path.casefold() == f"/repos/{repo}".casefold()


def first_valid(repo: str, numbers: Iterable[int], gh: Gh) -> int | None:
    """Return the first de-duplicated number that is an open same-repository issue."""
    checked: set[int] = set()
    for number in numbers:
        if number in checked:
            continue
        checked.add(number)
        if is_open_issue(repo, number, gh):
            return number
    return None


def candidate_numbers(repo: str, limit: int, gh: Gh) -> Iterable[int]:
    """References from recent main commits and their PRs, newest first."""
    commits = gh(f"repos/{repo}/commits?sha=main&per_page={limit}")
    if not isinstance(commits, list):
        return
    for commit in commits:
        message = (commit.get("commit") or {}).get("message", "")
        yield from references(message)
        sha = commit.get("sha")
        if not sha:
            continue
        pulls = gh(f"repos/{repo}/commits/{sha}/pulls")
        for pull in pulls if isinstance(pulls, list) else []:
            yield from references(pull.get("body"))


def resolve(repo: str, gh: Gh = gh_api, limit: int = DEFAULT_LIMIT) -> int | None:
    """Return the first valid open issue number, or None when none exists."""
    return first_valid(repo, candidate_numbers(repo, limit, gh), gh)


def resolve_body(repo: str, text: str, gh: Gh = gh_api) -> int | None:
    """Return the first valid open issue referenced by a pull request body."""
    return first_valid(repo, references(text), gh)


def main(argv: list[str] | None = None) -> int:
    """CLI entry point; prints the issue number or exits 1 with a blocker."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--limit", type=int, default=DEFAULT_LIMIT)
    parser.add_argument(
        "--pr-body",
        action="store_true",
        help="read an existing pull request body from stdin and validate its issue reference",
    )
    args = parser.parse_args(argv)
    repo = os.environ.get("GITHUB_REPOSITORY", "")
    if not repo:
        print("GITHUB_REPOSITORY is required", file=sys.stderr)
        return 2
    if args.pr_body:
        number = resolve_body(repo, sys.stdin.read())
        if number is None:
            print(
                "The pull request body does not reference an open "
                "same-repository issue; refusing to refresh an orphan "
                "regeneration PR.",
                file=sys.stderr,
            )
            return 1
        print(number)
        return 0
    number = resolve(repo, limit=args.limit)
    if number is None:
        print(
            "No open same-repository issue is referenced by the last "
            f"{args.limit} commits on main; refusing to publish an orphan "
            "regeneration PR. Reference an executable issue in the landing PR.",
            file=sys.stderr,
        )
        return 1
    print(number)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

"""Deterministic fixture tests for the route-regeneration issue resolver (#5967)."""

from __future__ import annotations

import importlib.util
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "resolve_route_regeneration_issue.py"
SPEC = importlib.util.spec_from_file_location("resolve_route_regeneration_issue", SCRIPT)
assert SPEC and SPEC.loader
resolver = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = resolver
SPEC.loader.exec_module(resolver)

REPO = "owner/repo"


def fake_gh(commits, pulls=None, issues=None):
    """Build a fake ``gh api`` reader over canned commits, PRs and issues."""
    pulls = pulls or {}
    issues = issues or {}

    def gh(path: str):
        if path.startswith(f"repos/{REPO}/commits?"):
            return commits
        if path.startswith(f"repos/{REPO}/commits/") and path.endswith("/pulls"):
            return pulls.get(path.split("/")[-2], [])
        if path.startswith(f"repos/{REPO}/issues/"):
            return issues.get(int(path.rsplit("/", 1)[1]))  # missing/deleted -> None
        raise AssertionError(path)

    return gh


def commit(sha: str, message: str = "chore") -> dict:
    """Build a minimal commit payload."""
    return {"sha": sha, "commit": {"message": message}}


def test_references_ignore_cross_repo_and_duplicates() -> None:
    """Only same-repository, de-duplicated references count."""
    text = "Refs #12, also other/repo#99 and x#7, then #12 and #30"
    assert resolver.references(text) == [12, 30]
    assert resolver.references(None) == []


def test_open_issue_from_landing_pr_body_is_selected() -> None:
    """An open issue named by the landing PR is chosen."""
    gh = fake_gh(
        [commit("a1")],
        pulls={"a1": [{"body": "Closes #5898"}]},
        issues={5898: {"state": "open"}},
    )
    assert resolver.resolve(REPO, gh) == 5898


def test_existing_open_issue_from_commit_message_is_selected() -> None:
    """An existing open issue referenced by a commit is chosen."""
    gh = fake_gh(
        [commit("a1", "fix(routes): refresh artifacts Refs #5967")],
        issues={5967: {"state": "open"}},
    )
    assert resolver.resolve(REPO, gh) == 5967


def test_deleted_issue_is_skipped_for_next_valid_reference() -> None:
    """A deleted issue is skipped for the next valid one."""
    # #4931 is deleted (None, as GitHub HTTP 410); the older commit names #5898.
    gh = fake_gh(
        [commit("a1", "Refs #4931"), commit("b2", "Refs #5898")],
        issues={5898: {"state": "open"}},
    )
    assert resolver.resolve(REPO, gh) == 5898


def test_missing_issue_is_skipped_for_next_valid_reference() -> None:
    """A missing issue is skipped for the next valid one."""
    # #77 is missing (None, as GitHub HTTP 404); the older commit names #5898.
    gh = fake_gh(
        [commit("a1", "Refs #77"), commit("b2", "Refs #5898")],
        issues={5898: {"state": "open"}},
    )
    assert resolver.resolve(REPO, gh) == 5898


def test_closed_issue_and_pull_request_numbers_are_rejected() -> None:
    """Closed issues and pull requests never qualify."""
    gh = fake_gh(
        [commit("a1", "Refs #1 and #2")],
        issues={1: {"state": "closed"}, 2: {"state": "open", "pull_request": {}}},
    )
    assert resolver.resolve(REPO, gh) is None


def test_no_references_returns_none() -> None:
    """No references means no issue."""
    assert resolver.resolve(REPO, fake_gh([commit("a1", "no refs")])) is None


def test_main_reports_blocker_without_issue(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    """The CLI fails with an orphan blocker message."""
    monkeypatch.setenv("GITHUB_REPOSITORY", REPO)
    monkeypatch.setattr(resolver, "resolve", lambda *a, **k: None)
    assert resolver.main([]) == 1
    assert "orphan" in capsys.readouterr().err


def test_main_prints_issue_number(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    """The CLI prints the resolved issue number."""
    monkeypatch.setenv("GITHUB_REPOSITORY", REPO)
    monkeypatch.setattr(resolver, "resolve", lambda *a, **k: 77)
    assert resolver.main([]) == 0
    assert capsys.readouterr().out.strip() == "77"


def test_workflow_uses_resolver_and_has_no_hardcoded_issue() -> None:
    """The workflow resolves its issue instead of hardcoding one."""
    workflow = (ROOT / ".github" / "workflows" / "regenerate-routes.yml").read_text()
    assert "#4931" not in workflow
    assert "scripts/resolve_route_regeneration_issue.py" in workflow
    # The resolver must run before the branch is pushed so a blocker leaves no orphan.
    assert workflow.index("resolve_route_regeneration_issue.py") < workflow.index(
        'git push -u origin "$branch"'
    )
    assert "Refs #'\"${issue}\"'" in workflow


def test_regeneration_workflow_refreshes_live_route_census() -> None:
    """The regeneration workflow refreshes and commits the live route census."""
    workflow = (ROOT / ".github" / "workflows" / "regenerate-routes.yml").read_text()
    assert "node scripts/generate_live_route_census.mjs" in workflow
    assert "docs/api/live-route-census.json" in workflow
    assert "docs/api/LIVE_ROUTE_CENSUS.md" in workflow

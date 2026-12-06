"""Deterministic fixture tests for the route-regeneration issue resolver (#5967)."""

from __future__ import annotations

import importlib.util
import subprocess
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
            issue = issues.get(int(path.rsplit("/", 1)[1]))  # missing/deleted -> None
            if isinstance(issue, dict) and "repository_url" not in issue:
                issue = {**issue, "repository_url": f"https://api.github.com/repos/{REPO}"}
            return issue
        raise AssertionError(path)

    return gh


def commit(sha: str, message: str = "chore") -> dict:
    """Build a minimal commit payload."""
    return {"sha": sha, "commit": {"message": message}}


def completed(
    returncode: int, stdout: str = "", stderr: str = ""
) -> subprocess.CompletedProcess[str]:
    """Build a completed ``gh api`` process result."""
    return subprocess.CompletedProcess(["gh", "api"], returncode, stdout, stderr)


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


def test_deleted_issue_is_skipped_for_next_valid_reference() -> None:
    """A deleted issue is skipped for the next valid one."""
    # #4931 is deleted (None, as GitHub HTTP 410); the older commit names #5898.
    gh = fake_gh(
        [commit("a1", "Refs #4931"), commit("b2", "Refs #5898")],
        issues={5898: {"state": "open"}},
    )
    assert resolver.resolve(REPO, gh) == 5898


def test_closed_issue_is_rejected() -> None:
    """A closed issue cannot be used for a new regeneration PR."""
    gh = fake_gh([commit("a1", "Refs #1")], issues={1: {"state": "closed"}})
    assert resolver.resolve(REPO, gh) is None


def test_pull_request_number_is_rejected() -> None:
    """A pull request number must not be treated as an issue reference."""
    gh = fake_gh(
        [commit("a1", "Refs #2")],
        issues={2: {"state": "open", "pull_request": {}}},
    )
    assert resolver.resolve(REPO, gh) is None


def test_issue_from_another_repository_is_rejected() -> None:
    """A redirected (transferred) issue in another repository is not same-repo."""
    gh = fake_gh(
        [commit("a1", "Refs #9")],
        issues={
            9: {
                "state": "open",
                "repository_url": "https://api.github.com/repos/other/repo",
            }
        },
    )
    assert resolver.resolve(REPO, gh) is None


def test_issue_without_repository_identity_is_rejected() -> None:
    """Missing repository identity fails closed instead of trusting the number."""
    gh = fake_gh(
        [commit("a1", "Refs #9")],
        issues={9: {"state": "open", "repository_url": None}},
    )
    assert resolver.resolve(REPO, gh) is None


def test_missing_referenced_issue_is_rejected() -> None:
    """A referenced issue that no longer exists (404/missing) is not usable."""
    # Issue 404 is absent from the canned issues map, so fake_gh returns None.
    gh = fake_gh([commit("a1", "Refs #404")], issues={})
    assert resolver.resolve(REPO, gh) is None


def test_no_issue_reference_returns_none() -> None:
    """No issue reference in recent commits means no valid issue to publish against."""
    assert resolver.resolve(REPO, fake_gh([commit("a1", "no refs")])) is None


@pytest.mark.parametrize("status", [404, 410])
def test_gh_api_treats_missing_and_deleted_issues_as_absent(
    monkeypatch: pytest.MonkeyPatch, status: int
) -> None:
    """Missing (404) and deleted (410) issues fail closed as absent, not selected."""
    monkeypatch.setattr(
        resolver.subprocess,
        "run",
        lambda *args, **kwargs: completed(1, stderr=f"gh: Not Found (HTTP {status})"),
    )
    assert resolver.gh_api("repos/owner/repo/issues/7") is None


def test_gh_api_surfaces_other_failures(monkeypatch: pytest.MonkeyPatch) -> None:
    """A non-absence API failure raises instead of silently resolving no issue."""
    monkeypatch.setattr(
        resolver.subprocess,
        "run",
        lambda *args, **kwargs: completed(1, stderr="gh: Server Error (HTTP 500)"),
    )
    with pytest.raises(RuntimeError, match="HTTP 500"):
        resolver.gh_api("repos/owner/repo/issues/7")


def test_gh_api_returns_issue_payload(monkeypatch: pytest.MonkeyPatch) -> None:
    """A successful lookup returns the parsed issue payload."""
    monkeypatch.setattr(
        resolver.subprocess,
        "run",
        lambda *args, **kwargs: completed(0, stdout='{"number": 7, "state": "open"}'),
    )
    assert resolver.gh_api("repos/owner/repo/issues/7") == {"number": 7, "state": "open"}


def test_main_requires_github_repository(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    """The CLI refuses to guess a repository and exits with a usage error."""
    monkeypatch.delenv("GITHUB_REPOSITORY", raising=False)
    assert resolver.main([]) == 2
    assert "GITHUB_REPOSITORY is required" in capsys.readouterr().err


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


def test_workflow_preserves_bot_ownership_generation_gating_and_deploy() -> None:
    """Regeneration stays bot-owned, deterministic, CI-gated, and deploy-dispatching."""
    workflow = (ROOT / ".github" / "workflows" / "regenerate-routes.yml").read_text()

    # Bot branch ownership: dedicated branch, lease-protected refresh, bot identity.
    assert "branch='automation/route-regeneration/current'" in workflow
    assert "--force-with-lease=" in workflow
    assert "github-actions[bot]" in workflow

    # Deterministic generation and verification before publishing.
    assert "node scripts/generate_route_burndown.mjs" in workflow
    assert "node scripts/generate_vercel_routes.mjs" in workflow
    assert "node scripts/generate_vercel_routes.mjs --check" in workflow
    assert "node scripts/generate_route_burndown.mjs --check" in workflow
    assert "node scripts/generate_live_route_census.mjs --check" in workflow

    # Required CI gating: auto-merge (no bypass), CI Summary is the gate.
    assert 'gh pr merge --repo "$GITHUB_REPOSITORY" --auto --squash "$pr"' in workflow
    assert "No bypass and no CI-skipping commit marker" in workflow

    # Deploy dispatch remains intact for merged regeneration PRs.
    assert "dispatch-production-deploy.sh" in workflow
    assert "factory_dispatch_production_deploy" in workflow
    assert "deploy-after-regeneration:" in workflow
    assert "pull_request_target" in workflow

"""Merge-time release persist waits for the deploy instead of failing (#7436).

Injected fakes only: no GitHub, production health, Vercel, or database call.
"""

from __future__ import annotations

from pathlib import Path

import pytest

from scripts import deployed_revision as revisions
from scripts import release_deploy_wait as wait

OLD_SHA = "1" * 40
MERGE_SHA = "2" * 40
HISTORY = [OLD_SHA, MERGE_SHA]


def _ancestor(target: str, revision: str) -> bool:
    return HISTORY.index(target) <= HISTORY.index(revision)


def _verdict(
    alias: str | None,
    content: str | None,
    *,
    alias_error: str | None = None,
    content_error: str | None = None,
) -> revisions.DeployedRevisionVerdict:
    return revisions.deployed_revision_verdict(
        MERGE_SHA,
        alias_revision=alias,
        content_revision=content,
        alias_error=alias_error,
        content_error=content_error,
        is_ancestor=_ancestor,
    )


def _pull(number: int = 7436) -> dict[str, object]:
    return {
        "number": number,
        "merged_at": "2026-12-20T08:00:00Z",
        "updated_at": "2026-12-20T08:00:00Z",
        "merge_commit_sha": MERGE_SHA,
        "title": "Reader change",
        "base": {"ref": "main"},
    }


def test_decide_publishes_when_alias_and_content_contain_the_merge() -> None:
    """A merge that production contains is published now."""
    assert wait.decide(_verdict(MERGE_SHA, MERGE_SHA)) == wait.PUBLISH


@pytest.mark.parametrize(
    ("alias", "content"),
    [(OLD_SHA, OLD_SHA), (MERGE_SHA, OLD_SHA), (OLD_SHA, MERGE_SHA)],
)
def test_decide_waits_on_normal_deploy_lag(alias: str, content: str) -> None:
    """Either reader behind the merge is lag, not an error."""
    assert wait.decide(_verdict(alias, content)) == wait.WAIT


@pytest.mark.parametrize(
    ("alias", "content", "alias_error", "content_error"),
    [
        (None, MERGE_SHA, "alias api 503", None),
        (MERGE_SHA, None, None, "health timeout"),
        (None, OLD_SHA, None, None),
        (OLD_SHA, None, None, None),
    ],
)
def test_decide_still_fails_when_evidence_is_missing(
    alias: str | None,
    content: str | None,
    alias_error: str | None,
    content_error: str | None,
) -> None:
    """Missing evidence is not deploy lag: the run stays red."""
    verdict = _verdict(alias, content, alias_error=alias_error, content_error=content_error)
    with pytest.raises(wait.RecoveryError, match="deployed revision unavailable"):
        wait.decide(verdict)


def test_decide_for_pr_reads_the_merge_sha_and_reports_wait() -> None:
    """The merge SHA comes from the pull request, and lag gives a wait."""
    seen: list[str | None] = []

    def fetch_verdict(target: str | None) -> revisions.DeployedRevisionVerdict:
        seen.append(target)
        return _verdict(OLD_SHA, OLD_SHA)

    result = wait.decide_for_pr(
        "acme/widgets",
        7436,
        request_json=lambda url: _pull(),
        fetch_verdict=fetch_verdict,
    )
    assert seen == [MERGE_SHA]
    assert result["decision"] == wait.WAIT
    assert result["deployed"] == "false"
    assert result["merge_sha"] == MERGE_SHA
    assert result["alias_revision"] == OLD_SHA


def test_decide_for_pr_rejects_a_bad_pr_number() -> None:
    """A pull request number below one is refused."""
    with pytest.raises(wait.RecoveryError, match="positive"):
        wait.decide_for_pr("acme/widgets", 0, request_json=lambda url: _pull())


def test_main_waits_green_and_writes_outputs(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    """A wait ends the step green and says why in the summary."""
    output = tmp_path / "output.txt"
    summary = tmp_path / "summary.md"
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))
    monkeypatch.setenv("GITHUB_STEP_SUMMARY", str(summary))
    monkeypatch.setattr(
        wait,
        "decide_for_pr",
        lambda repository, pr, health_url: {
            "decision": wait.WAIT,
            "deployed": "false",
            "merge_sha": MERGE_SHA,
            "alias_revision": OLD_SHA,
            "content_revision": OLD_SHA,
        },
    )
    assert wait.main(["--repository", "acme/widgets", "--pr", "7436"]) == 0
    assert output.read_text(encoding="utf-8") == "deployed=false\n"
    text = summary.read_text(encoding="utf-8")
    assert "PR #7436 waits for the deploy" in text
    assert "Nothing was published" in text


def test_main_fails_when_evidence_is_missing(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    """Missing deploy evidence still fails the step."""
    output = tmp_path / "output.txt"
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))

    def broken(repository: str, pr: int, health_url: str) -> dict[str, str]:
        raise wait.RecoveryError("deployed revision unavailable: alias_error=x")

    monkeypatch.setattr(wait, "decide_for_pr", broken)
    assert wait.main(["--repository", "acme/widgets", "--pr", "7436"]) == 1
    assert not output.exists()

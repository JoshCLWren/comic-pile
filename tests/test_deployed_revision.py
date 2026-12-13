"""Deployed-revision verdict precedence and divergence-window tests.

These tests use only injected fakes: they never call the Vercel API,
production health, GitHub, or a database. They pin the owner precedence --
alias API is deployment truth, health build identity is content truth, and
repository HEAD is never deployment evidence -- for both deploy
verification and the release-recovery publication gate.
"""

from __future__ import annotations

import importlib.util
import sys
from datetime import UTC, datetime, timedelta
from pathlib import Path
from types import ModuleType
from urllib.parse import parse_qs, urlparse

import pytest

from scripts import deployed_revision as deployed
from scripts import release_recovery as recovery

REPOSITORY = "JoshCLWren/comic-pile"
TARGET_SHA = "a" * 40
ALIAS_TIP = "b" * 40
OLDER_TIP = "c" * 40
HEAD_SHA = "d" * 40
PROJECT_ID = "prj_test"

# Ancestry facts: TARGET is contained in ALIAS_TIP but not in OLDER_TIP, and
# HEAD_SHA is contained in neither (it is only a repo-HEAD trigger input).
_ANCESTRY = {(TARGET_SHA, ALIAS_TIP)}


def _is_ancestor(ancestor: str, descendant: str) -> bool:
    return ancestor == descendant or (ancestor, descendant) in _ANCESTRY


def _health(revision: str) -> dict[str, object]:
    return {
        "status": "ok",
        "build": {"package": recovery.NATIVE_BUILD_PACKAGE, "revision": revision},
    }


def _alias_payload(**overrides: object) -> dict[str, object]:
    payload: dict[str, object] = {
        "projectId": PROJECT_ID,
        "readyState": "READY",
        "target": "production",
        "aliasError": None,
        "alias": [deployed.PRODUCTION_ALIAS],
        "meta": {
            "githubCommitRef": "main",
            "githubOrg": deployed.EXPECTED_VERCEL_ORG,
            "githubRepo": deployed.EXPECTED_VERCEL_REPO,
            "githubCommitSha": ALIAS_TIP,
        },
    }
    payload.update(overrides)
    return payload


def _load_verify_module() -> ModuleType:
    path = (
        Path(__file__).resolve().parents[1] / ".github" / "scripts" / "verify_vercel_production.py"
    )
    spec = importlib.util.spec_from_file_location("verify_vercel_production", path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def _pull(number: int, sha: str, hours_ago: float = 1) -> dict[str, object]:
    merged_at = (datetime.now(UTC) - timedelta(hours=hours_ago)).isoformat().replace("+00:00", "Z")
    return {
        "number": number,
        "merged_at": merged_at,
        "updated_at": merged_at,
        "merge_commit_sha": sha,
        "title": f"Reader change {number}",
        "base": {"ref": "main"},
    }


def _pull_pages(pulls: list[dict[str, object]]) -> recovery.FetchJson:
    def fetch(url: str) -> object:
        parsed = urlparse(url)
        assert parsed.path.endswith("/pulls")
        page = int(parse_qs(parsed.query).get("page", ["1"])[0])
        return pulls if page == 1 else []

    return fetch


def _verdict_for(
    *,
    alias_revision: str | None,
    content_revision: str | None,
    alias_error: str | None = None,
    target: str | None = TARGET_SHA,
) -> deployed.DeployedRevisionVerdict:
    return deployed.deployed_revision_verdict(
        target,
        alias_revision=alias_revision,
        content_revision=content_revision,
        alias_error=alias_error,
        is_ancestor=_is_ancestor,
    )


def test_alias_ahead_of_content_deploys_but_recovery_waits() -> None:
    """Alias truth passes deploy verification; lagging content blocks publish."""
    verdict = _verdict_for(alias_revision=ALIAS_TIP, content_revision=OLDER_TIP)
    assert verdict.deployed is True
    assert verdict.alias_contains_target is True
    assert verdict.content_contains_target is False
    assert verdict.publishable is False

    with pytest.raises(recovery.RecoveryError, match="not contained"):
        recovery.verify_deployed(
            TARGET_SHA,
            fetch_verdict=lambda target: verdict,
            is_ancestor=_is_ancestor,
        )


def test_alias_ahead_deploy_verification_entrypoint_passes(
    capsys: pytest.CaptureFixture[str],
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """The stable deploy script exits 0 on alias truth despite content lag."""
    module = _load_verify_module()
    verdict = _verdict_for(alias_revision=ALIAS_TIP, content_revision=OLDER_TIP, target=None)
    monkeypatch.setattr(module, "fetch_deployed_revision_verdict", lambda *args, **kwargs: verdict)
    assert module.main() == 0
    assert capsys.readouterr().out.strip() == ALIAS_TIP


def test_alias_behind_content_is_not_deployed() -> None:
    """Content containment cannot override a lagging alias (deployment truth)."""
    verdict = _verdict_for(alias_revision=OLDER_TIP, content_revision=ALIAS_TIP)
    assert verdict.deployed is False
    assert verdict.content_contains_target is True
    assert verdict.publishable is False

    with pytest.raises(recovery.RecoveryError, match="not contained"):
        recovery.verify_deployed(
            TARGET_SHA,
            fetch_verdict=lambda target: verdict,
            is_ancestor=_is_ancestor,
        )


def test_alias_api_error_is_fail_closed_and_distinguished() -> None:
    """Unknown alias evidence differs from, and fails like, not-deployed."""
    verdict = _verdict_for(
        alias_revision=None,
        content_revision=ALIAS_TIP,
        alias_error="alias API HTTP 503",
    )
    assert verdict.deployed is False
    assert verdict.publishable is False
    assert verdict.alias_error == "alias API HTTP 503"
    assert any("alias_error=alias API HTTP 503" in item for item in verdict.evidence)

    loaded = deployed.fetch_deployed_revision_verdict(
        TARGET_SHA,
        is_ancestor=_is_ancestor,
        load_alias_revision=lambda: (None, "alias API HTTP 503"),
        load_content_revision=lambda: ALIAS_TIP,
    )
    assert loaded.deployed is False
    assert loaded.alias_error == "alias API HTTP 503"


def test_alias_api_error_entrypoint_fails_closed(
    capsys: pytest.CaptureFixture[str],
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """The deploy script prints no SHA and exits 1 when the alias API errors."""
    module = _load_verify_module()
    verdict = _verdict_for(
        alias_revision=None,
        content_revision=ALIAS_TIP,
        alias_error="alias API HTTP 503",
        target=None,
    )
    monkeypatch.setattr(module, "fetch_deployed_revision_verdict", lambda *args, **kwargs: verdict)
    assert module.main() == 1
    captured = capsys.readouterr()
    assert captured.out == ""
    assert "alias API HTTP 503" in captured.err


def test_head_only_difference_never_counts_as_deployed() -> None:
    """A repo-HEAD trigger SHA with no alias/content evidence is not deployed."""
    verdict = _verdict_for(alias_revision=ALIAS_TIP, content_revision=ALIAS_TIP, target=HEAD_SHA)
    assert verdict.deployed is False
    assert verdict.publishable is False


def test_both_readers_containing_target_is_publishable() -> None:
    """Alias and content containment together satisfy the publication gate."""
    verdict = _verdict_for(alias_revision=ALIAS_TIP, content_revision=ALIAS_TIP)
    assert verdict.deployed is True
    assert verdict.publishable is True
    assert (
        recovery.verify_deployed(
            TARGET_SHA,
            fetch_verdict=lambda target: verdict,
            is_ancestor=_is_ancestor,
        )
        == ALIAS_TIP
    )


def test_loader_captures_health_failure_as_content_error() -> None:
    """A health failure leaves alias-deployed true but publishable false."""

    def fail_health(url: str) -> object:
        raise recovery.RecoveryError("production health response is not healthy")

    verdict = deployed.fetch_deployed_revision_verdict(
        TARGET_SHA,
        fetch_health_json=fail_health,
        is_ancestor=_is_ancestor,
        load_alias_revision=lambda: (ALIAS_TIP, None),
    )
    assert verdict.deployed is True
    assert verdict.publishable is False
    assert verdict.content_error is not None
    assert "not healthy" in verdict.content_error


def test_loader_reads_both_evidences_from_injected_sources() -> None:
    """The default content path parses the healthy native build identity."""
    verdict = deployed.fetch_deployed_revision_verdict(
        TARGET_SHA,
        fetch_health_json=lambda url: _health(ALIAS_TIP),
        is_ancestor=_is_ancestor,
        load_alias_revision=lambda: (ALIAS_TIP, None),
    )
    assert verdict.deployed is True
    assert verdict.publishable is True
    assert verdict.content_revision == ALIAS_TIP


def test_verified_alias_sha_requires_exact_ready_production_alias() -> None:
    """Only the exact READY production alias for the project verifies."""
    assert deployed.verified_alias_sha(_alias_payload(), PROJECT_ID) == ALIAS_TIP
    for overrides in (
        {"readyState": "BUILDING"},
        {"target": "preview"},
        {"aliasError": {"code": "broken"}},
        {"alias": ["preview.example.vercel.app"]},
        {"projectId": "prj_other"},
    ):
        assert deployed.verified_alias_sha(_alias_payload(**overrides), PROJECT_ID) is None


def _select(*, alias_revision: str, content_revision: str) -> recovery.JsonObject:
    base = _verdict_for(
        alias_revision=alias_revision, content_revision=content_revision, target=None
    )
    return recovery.select_sources(
        REPOSITORY,
        request_json=_pull_pages([_pull(2, TARGET_SHA)]),
        fetch_verdict=lambda target: base,
        is_ancestor=_is_ancestor,
        lookup=lambda repository, numbers, shas: [],
    )


def test_select_waits_when_alias_is_ahead_of_content() -> None:
    """Selection excludes a merge the serving content does not yet contain."""
    summary = _select(alias_revision=ALIAS_TIP, content_revision=OLDER_TIP)
    assert summary["needed"] is False
    assert summary["deployed_candidates"] == 0
    assert summary["alias_revision"] == ALIAS_TIP
    assert summary["content_revision"] == OLDER_TIP
    assert summary["deployed_revision"] == ALIAS_TIP


def test_select_waits_when_alias_is_behind_content() -> None:
    """Selection excludes a merge the alias deployment does not yet contain."""
    summary = _select(alias_revision=OLDER_TIP, content_revision=ALIAS_TIP)
    assert summary["needed"] is False
    assert summary["deployed_candidates"] == 0


def test_select_picks_source_when_both_readers_contain_merge() -> None:
    """Both evidences containing the merge makes the source selectable."""
    summary = _select(alias_revision=ALIAS_TIP, content_revision=ALIAS_TIP)
    assert summary["needed"] is True
    assert summary["pr_number"] == 2
    assert summary["merge_sha"] == TARGET_SHA

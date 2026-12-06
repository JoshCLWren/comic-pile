"""Focused tests for bounded, deployment-gated release recovery (issue #5693).

These tests use only injected fakes: they never call GitHub, production health,
or a database. They cover the failure classes that strand a release note and
the idempotency/deployment invariants required by the issue contract.
"""

from __future__ import annotations

import io
import json
from datetime import UTC, datetime, timedelta
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.parse import parse_qs, urlparse
from urllib.request import Request

import pytest

from scripts import release_recovery as recovery

DEPLOYED_SHA = "a" * 40
OLDER_SHA = "b" * 40
UNDEPLOYED_SHA = "c" * 40


def _health(revision: str = DEPLOYED_SHA, status: str = "ok") -> dict[str, object]:
    return {
        "status": status,
        "build": {
            "package": recovery.NATIVE_BUILD_PACKAGE,
            "revision": revision,
        },
    }


def _pull(number: int, sha: str, hours_ago: float = 1) -> dict[str, object]:
    merged_at = (
        (datetime.now(UTC) - timedelta(hours=hours_ago))
        .isoformat()
        .replace("+00:00", "Z")
    )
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


def test_github_requests_use_single_absolute_api_base() -> None:
    """Exercise all three callers through the real GitHub request constructor."""
    seen: list[str] = []
    expected = [
        "https://api.github.com/repos/JoshCLWren/comic-pile/pulls/9",
        "https://api.github.com/repos/JoshCLWren/comic-pile/pulls"
        "?state=closed&base=main&sort=updated&direction=desc&per_page=100&page=1",
        "https://api.github.com/repos/JoshCLWren/comic-pile/pulls/9/files?per_page=100&page=1",
    ]

    def load(request: Request, source: str) -> object:
        assert source == "GitHub API"
        seen.append(request.full_url)
        assert request.full_url == expected[len(seen) - 1]
        if len(seen) == 1:
            return _pull(9, DEPLOYED_SHA)
        if len(seen) == 2:
            return [_pull(9, DEPLOYED_SHA)]
        return [{"filename": "tests/test_roll.py"}]

    def fetch(url: str) -> object:
        return recovery._github_request(url, read_json=load)

    repository = "JoshCLWren/comic-pile"
    assert recovery._fetch_one(repository, 9, fetch).number == 9
    discovered = recovery._discover(repository, since_hours=72, request_json=fetch)
    assert [source.number for source in discovered] == [9]
    assert recovery._changed_files(repository, 9, fetch) == (
        [{"filename": "tests/test_roll.py"}],
        True,
    )
    assert seen == expected


def test_github_request_failure_does_not_expose_details(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """Transport errors identify the source without echoing sensitive details."""

    def fail(request: Request, timeout: int) -> None:
        raise URLError("private diagnostic and credentials")

    monkeypatch.setattr(recovery.urllib.request, "urlopen", fail)
    with pytest.raises(recovery.RecoveryError, match="^GitHub API request failed: URLError$"):
        recovery._github_request("https://api.github.com/repos/owner/name/pulls/9")


@pytest.mark.parametrize(
    "url",
    [
        "https://example.invalid/repos/owner/name/pulls/9",
        "http://api.github.com/repos/owner/name/pulls/9",
        "https://api.github.com.example.invalid/repos/owner/name/pulls/9",
        "https://api.github.com@other.invalid/repos/owner/name/pulls/9",
    ],
)
def test_github_request_rejects_urls_outside_api_base(
    url: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    """Reject untrusted destinations before the credential-bearing loader runs."""
    monkeypatch.setenv("GH_TOKEN", "fake-test-token")
    seen: list[Request] = []

    def load(request: Request, source: str) -> object:
        seen.append(request)
        return {}

    with pytest.raises(recovery.RecoveryError, match="must target the GitHub API base"):
        recovery._github_request(url, read_json=load)
    assert not seen


def test_github_request_resolves_default_loader_at_call_time(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """Use the current default loader and send credentials only to the API."""
    monkeypatch.setenv("GH_TOKEN", "fake-test-token")

    def load(request: Request, source: str) -> object:
        assert request.full_url == "https://api.github.com/repos/owner/name/pulls/9"
        assert request.get_header("Authorization") == "Bearer fake-test-token"
        assert source == "GitHub API"
        return {"ok": True}

    monkeypatch.setattr(recovery, "_read_json", load)
    assert recovery._github_request(
        "https://api.github.com/repos/owner/name/pulls/9"
    ) == {"ok": True}


def test_github_http_failure_does_not_expose_response_body(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """Report only the HTTP status, never the server response or reason."""

    def fail(request: Request, timeout: int) -> None:
        raise HTTPError(
            request.full_url, 403, "private reason", None, io.BytesIO(b"secret body")
        )

    monkeypatch.setattr(recovery.urllib.request, "urlopen", fail)
    with pytest.raises(recovery.RecoveryError, match="^GitHub API request failed: HTTP 403$"):
        recovery._github_request("https://api.github.com/repos/owner/name/pulls/9")


def test_github_invalid_json_does_not_expose_response_body(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """Invalid JSON is classified without including the response payload."""

    def load(request: Request, timeout: int) -> io.BytesIO:
        return io.BytesIO(b"private invalid JSON")

    monkeypatch.setattr(recovery.urllib.request, "urlopen", load)
    with pytest.raises(recovery.RecoveryError, match="^GitHub API returned invalid JSON$"):
        recovery._github_request("https://api.github.com/repos/owner/name/pulls/9")


def test_production_revision_accepts_only_healthy_native_identity() -> None:
    """Only a healthy native production build identity yields a revision."""
    assert recovery.production_revision(_health()) == DEPLOYED_SHA

    for payload in (
        _health(status="degraded"),
        {"status": "ok", "build": {"package": "legacy-python", "revision": DEPLOYED_SHA}},
        {"status": "ok", "build": {"package": recovery.NATIVE_BUILD_PACKAGE}},
        {"status": "ok"},
        [],
    ):
        with pytest.raises(recovery.RecoveryError):
            recovery.production_revision(payload)


def test_deployed_sources_excludes_merges_missing_from_live_revision() -> None:
    """Merges absent from the deployed revision are filtered out."""
    sources = [
        recovery.Source(1, "2026-11-25T00:00:00Z", OLDER_SHA, "older"),
        recovery.Source(2, "2026-11-25T01:00:00Z", UNDEPLOYED_SHA, "not deployed"),
    ]
    deployed = recovery.deployed_sources(
        sources, DEPLOYED_SHA, lambda sha, live: sha == OLDER_SHA
    )
    assert deployed == [sources[0]]


def test_select_missing_source_picks_oldest_unrecorded_source() -> None:
    """The oldest source without a ledger row is selected."""
    sources = [
        recovery.Source(1, "2026-11-25T00:00:00Z", OLDER_SHA, "older"),
        recovery.Source(2, "2026-11-25T01:00:00Z", DEPLOYED_SHA, "newer"),
    ]
    assert recovery.select_missing_source(sources, [(1, OLDER_SHA)]) == sources[1]


def test_select_missing_source_is_idempotent_when_all_recorded() -> None:
    """Repeated selection is a no-op once every source is recorded."""
    sources = [recovery.Source(1, "2026-11-25T00:00:00Z", OLDER_SHA, "older")]
    assert recovery.select_missing_source(sources, [(1, OLDER_SHA)]) is None


def test_select_missing_source_fails_closed_on_ambiguous_provenance() -> None:
    """Ambiguous ledger provenance fails closed instead of guessing."""
    source = recovery.Source(7, "2026-11-25T00:00:00Z", DEPLOYED_SHA, "ambiguous")
    with pytest.raises(recovery.RecoveryError, match="provenance conflict"):
        recovery.select_missing_source([source], [(7, OLDER_SHA), (8, DEPLOYED_SHA)])


def test_select_sources_uses_deployed_provenance_not_just_merge_time() -> None:
    """Only deployed merges are considered even when older undeployed merges exist."""
    pulls = [
        _pull(1, UNDEPLOYED_SHA, hours_ago=3),
        _pull(2, DEPLOYED_SHA, hours_ago=2),
    ]
    seen: dict[str, object] = {}

    def lookup(
        repository: str, numbers: list[int], shas: list[str]
    ) -> list[tuple[int | None, str | None]]:
        seen["numbers"] = numbers
        seen["shas"] = shas
        return []

    summary = recovery.select_sources(
        "JoshCLWren/comic-pile",
        request_json=_pull_pages(pulls),
        fetch_revision=lambda: DEPLOYED_SHA,
        is_ancestor=lambda sha, live: sha == DEPLOYED_SHA,
        lookup=lookup,
    )
    assert summary["needed"] is True
    assert summary["pr_number"] == 2
    assert summary["merge_sha"] == DEPLOYED_SHA
    assert summary["deployed_revision"] == DEPLOYED_SHA
    assert summary["missing_count"] == 1
    # The ledger is queried only for deployed sources; an undeployed merge can
    # never become a release candidate.
    assert seen["numbers"] == [2]
    assert seen["shas"] == [DEPLOYED_SHA]


def test_select_sources_reports_no_work_when_deployed_source_already_recorded() -> None:
    """A recorded deployed source produces no dispatch."""
    summary = recovery.select_sources(
        "JoshCLWren/comic-pile",
        request_json=_pull_pages([_pull(4, DEPLOYED_SHA)]),
        fetch_revision=lambda: DEPLOYED_SHA,
        is_ancestor=lambda sha, live: True,
        lookup=lambda repository, numbers, shas: [(4, DEPLOYED_SHA)],
    )
    assert summary["needed"] is False
    assert summary["pr_number"] is None
    assert summary["missing_count"] == 0


def test_select_sources_rejects_a_lookback_beyond_its_bound() -> None:
    """Discovery lookback is bounded."""
    with pytest.raises(recovery.RecoveryError, match="lookback"):
        recovery.select_sources(
            "JoshCLWren/comic-pile",
            since_hours=recovery.MAX_LOOKBACK_HOURS + 1,
            fetch_revision=lambda: DEPLOYED_SHA,
        )


def test_gap_source_is_visible_only_with_the_wider_bounded_lookback() -> None:
    """A Nov 25 gap needs the manual 168h window, not the deploy-time 72h one."""
    # ~100 hours old: outside the deploy-triggered default but inside the
    # bounded maximum used by a manual gap recovery dispatch.
    gap_pull = _pull(5867, OLDER_SHA, hours_ago=100)
    recent_pull = _pull(5881, DEPLOYED_SHA, hours_ago=2)

    def summary(since_hours: int) -> recovery.JsonObject:
        return recovery.select_sources(
            "JoshCLWren/comic-pile",
            since_hours=since_hours,
            request_json=_pull_pages([gap_pull, recent_pull]),
            fetch_revision=lambda: DEPLOYED_SHA,
            is_ancestor=lambda sha, live: True,
            lookup=lambda repository, numbers, shas: [(5881, DEPLOYED_SHA)],
        )

    default_run = summary(72)
    assert default_run["needed"] is False
    assert default_run["missing_count"] == 0

    gap_run = summary(recovery.MAX_LOOKBACK_HOURS)
    assert gap_run["needed"] is True
    assert gap_run["pr_number"] == 5867
    assert gap_run["merge_sha"] == OLDER_SHA
    assert gap_run["missing_sources"] == [
        {"pr_number": 5867, "merge_sha": OLDER_SHA}
    ]


def test_parse_anchor_is_timezone_aware_future_safe_and_bounded() -> None:
    """An explicit anchor is usable for an old gap but cannot be unbounded."""
    now = datetime(2026, 12, 6, 12, 0, tzinfo=UTC)
    anchor = now - timedelta(hours=240)

    assert recovery.parse_anchor(anchor.isoformat(), now=now) == anchor
    assert recovery.parse_anchor(anchor.strftime("%Y-%m-%dT%H:%M:%SZ"), now=now) == anchor

    for invalid in (
        "2026-11-25T20:20:00",  # naive
        (now + timedelta(hours=1)).isoformat(),  # future
        (now - timedelta(hours=recovery.MAX_ANCHOR_AGE_HOURS + 1)).isoformat(),
        "not-a-timestamp",
    ):
        with pytest.raises(recovery.RecoveryError, match="recovery anchor"):
            recovery.parse_anchor(invalid, now=now)


def test_anchored_discovery_filters_on_the_server_side() -> None:
    """An anchored window sends its lower bound to GitHub, not just locally."""
    seen: list[str] = []
    anchor = datetime(2026, 11, 25, 20, 20, tzinfo=UTC)

    def fetch(url: str) -> object:
        seen.append(url)
        return []

    assert recovery._discover(
        "JoshCLWren/comic-pile", since_hours=72, since=anchor, request_json=fetch
    ) == []
    query = parse_qs(urlparse(seen[0]).query)
    assert query["since"] == [anchor.isoformat()]
    assert query["page"] == ["1"]


def test_anchored_window_reaches_a_gap_beyond_the_relative_lookback() -> None:
    """The aged Nov 25 gap stays reachable via a bounded explicit anchor."""
    gap_pull = _pull(5867, OLDER_SHA, hours_ago=240)
    recent_pull = _pull(5881, DEPLOYED_SHA, hours_ago=2)

    def summary(anchor: datetime | None) -> recovery.JsonObject:
        return recovery.select_sources(
            "JoshCLWren/comic-pile",
            since_hours=72,
            since=anchor,
            request_json=_pull_pages([gap_pull, recent_pull]),
            fetch_revision=lambda: DEPLOYED_SHA,
            is_ancestor=lambda sha, live: True,
            lookup=lambda repository, numbers, shas: [(5881, DEPLOYED_SHA)],
        )

    relative = summary(None)
    assert relative["needed"] is False
    assert relative["anchor"] is None

    anchored = summary(datetime.now(UTC) - timedelta(hours=250))
    assert anchored["needed"] is True
    assert anchored["pr_number"] == 5867
    assert anchored["merge_sha"] == OLDER_SHA
    assert anchored["anchor"] is not None
    assert anchored["missing_sources"] == [
        {"pr_number": 5867, "merge_sha": OLDER_SHA}
    ]

    # The anchor is a lower bound, not an unbounded rescan: a newer anchor
    # excludes the aged source again.
    newer = summary(datetime.now(UTC) - timedelta(hours=60))
    assert newer["needed"] is False


def test_anchored_gap_beyond_three_discovery_pages_is_reachable() -> None:
    """A real older gap spans more pages than the relative-lookback bound."""

    def paged(url: str) -> object:
        page = int(parse_qs(urlparse(url).query).get("page", ["1"])[0])
        if page < 5:
            return [_pull(100 + page + index, DEPLOYED_SHA) for index in range(100)]
        return [_pull(5867, OLDER_SHA, hours_ago=240)]

    summary = recovery.select_sources(
        "JoshCLWren/comic-pile",
        since_hours=72,
        since=datetime.now(UTC) - timedelta(hours=250),
        request_json=paged,
        fetch_revision=lambda: DEPLOYED_SHA,
        is_ancestor=lambda sha, live: True,
        lookup=lambda repository, numbers, shas: [],
    )
    assert summary["needed"] is True
    assert summary["pr_number"] == 5867

    with pytest.raises(recovery.RecoveryError, match="bounded lookback"):
        recovery.select_sources(
            "JoshCLWren/comic-pile",
            since_hours=72,
            request_json=paged,
            fetch_revision=lambda: DEPLOYED_SHA,
        )


def test_verify_coverage_records_deployed_revision_and_ledger_ids() -> None:
    """Coverage proof records merge SHA, deployed revision, and ledger ids."""
    pulls = [
        _pull(5872, OLDER_SHA, hours_ago=100),
        _pull(5881, DEPLOYED_SHA, hours_ago=2),
    ]

    summary = recovery.verify_coverage(
        "JoshCLWren/comic-pile",
        since_hours=recovery.MAX_LOOKBACK_HOURS,
        request_json=_pull_pages(pulls),
        fetch_revision=lambda: DEPLOYED_SHA,
        is_ancestor=lambda sha, live: True,
        lookup=lambda repository, numbers, shas: [(2246, 5872, OLDER_SHA)],
    )

    assert summary["deployed_revision"] == DEPLOYED_SHA
    assert summary["deployed_candidates"] == 2
    assert summary["covered_count"] == 1
    assert summary["covered_sources"] == [
        {"pr_number": 5872, "merge_sha": OLDER_SHA, "ledger_id": 2246}
    ]
    assert summary["missing_count"] == 1
    assert summary["missing_sources"] == [
        {"pr_number": 5881, "merge_sha": DEPLOYED_SHA}
    ]


def test_verify_coverage_fails_closed_on_conflicting_ledger_provenance() -> None:
    """A row bound to a different source is never reported as covered."""
    with pytest.raises(recovery.RecoveryError, match="provenance conflict"):
        recovery.verify_coverage(
            "JoshCLWren/comic-pile",
            request_json=_pull_pages([_pull(9, DEPLOYED_SHA)]),
            fetch_revision=lambda: DEPLOYED_SHA,
            is_ancestor=lambda sha, live: True,
            lookup=lambda repository, numbers, shas: [(2250, 9, OLDER_SHA)],
        )


def test_select_sources_fails_closed_when_discovery_exceeds_page_bound() -> None:
    """An unbounded discovery page chain fails closed."""
    full_page = [_pull(index + 1, DEPLOYED_SHA) for index in range(100)]

    def fetch(url: str) -> object:
        return full_page

    with pytest.raises(recovery.RecoveryError, match="bounded lookback"):
        recovery.select_sources(
            "JoshCLWren/comic-pile",
            request_json=fetch,
            fetch_revision=lambda: DEPLOYED_SHA,
        )


def test_verify_deployed_rereads_live_revision_before_publication() -> None:
    """Publication is gated on fresh deployed ancestry."""
    calls: list[str] = []

    def fetch(health_url: str) -> str:
        calls.append(health_url)
        return DEPLOYED_SHA

    assert (
        recovery.verify_deployed(
            DEPLOYED_SHA,
            fetch_revision=fetch,
            is_ancestor=lambda sha, live: sha == live,
        )
        == DEPLOYED_SHA
    )
    assert calls == [recovery.PRODUCTION_HEALTH_URL]

    with pytest.raises(recovery.RecoveryError, match="not contained"):
        recovery.verify_deployed(
            UNDEPLOYED_SHA,
            fetch_revision=fetch,
            is_ancestor=lambda sha, live: sha == DEPLOYED_SHA,
        )


def test_verify_deployed_fails_when_production_is_unhealthy() -> None:
    """An unhealthy production health response blocks verification."""

    def fetch(health_url: str) -> str:
        raise recovery.RecoveryError("production health response is not healthy")

    with pytest.raises(recovery.RecoveryError, match="not healthy"):
        recovery.verify_deployed(DEPLOYED_SHA, fetch_revision=fetch)


def _candidate() -> dict[str, object]:
    return {
        "source_repository": "JoshCLWren/comic-pile",
        "source_pr_number": 9,
        "source_merge_sha": DEPLOYED_SHA,
        "visibility": "public",
        "status": "published",
        "category": "Feature",
        "title": "Reader navigation improves",
        "summary": "The reading queue now keeps your place between visits.",
        "provenance_json": {"reader_reachable_path": "/roll"},
    }


def test_ground_candidate_rewrites_only_a_complete_test_only_diff() -> None:
    """Complete test-only diffs become internal outcomes."""
    grounded, rewritten = recovery.ground_candidate(
        _candidate(),
        repository="JoshCLWren/comic-pile",
        pr_number=9,
        changed_files=lambda repository, pr: ([{"filename": "tests/test_roll.py"}], True),
    )
    assert rewritten is True
    assert grounded["visibility"] == "internal"
    assert grounded["category"] == "Internal"
    provenance = grounded["provenance_json"]
    assert isinstance(provenance, dict)
    assert provenance["reader_reachable"] is False
    assert "reader_reachable_path" not in provenance


def test_ground_candidate_leaves_product_or_incomplete_diffs_untouched() -> None:
    """Product and incomplete diffs are never rewritten."""
    for files, complete in (
        ([{"filename": "frontend/src/pages/RollPage.tsx"}], True),
        ([{"filename": "tests/test_roll.py"}], False),
        ([], True),
    ):
        payload = _candidate()
        grounded, rewritten = recovery.ground_candidate(
            payload,
            repository="JoshCLWren/comic-pile",
            pr_number=9,
            changed_files=lambda repository, pr, files=files, complete=complete: (
                files,
                complete,
            ),
        )
        assert rewritten is False
        assert grounded == payload


def test_ground_candidate_rejects_a_source_mismatch() -> None:
    """A candidate for a different source is rejected."""
    with pytest.raises(recovery.RecoveryError, match="does not match"):
        recovery.ground_candidate(
            _candidate(),
            repository="JoshCLWren/comic-pile",
            pr_number=10,
            changed_files=lambda repository, pr: ([], True),
        )


def test_is_test_file_recognizes_conventional_test_paths() -> None:
    """Conventional test paths are recognized without product heuristics."""
    assert recovery.is_test_file("tests/test_roll.py")
    assert recovery.is_test_file("frontend/src/unit/roll.test.tsx")
    assert recovery.is_test_file("native/roll-service/src/roll_test.rs")
    assert not recovery.is_test_file("frontend/src/pages/RollPage.tsx")
    assert not recovery.is_test_file("scripts/release_writer.py")


def test_load_candidate_rejects_oversized_files(tmp_path: Path) -> None:
    """Staged candidates are size bounded."""
    oversized = tmp_path / "candidate.json"
    oversized.write_text("x" * (recovery.MAX_CANDIDATE_BYTES + 1), encoding="utf-8")
    with pytest.raises(recovery.RecoveryError, match="oversized"):
        recovery._load_candidate(oversized)

    valid = tmp_path / "valid.json"
    valid.write_text(json.dumps(_candidate()), encoding="utf-8")
    assert recovery._load_candidate(valid)["source_pr_number"] == 9

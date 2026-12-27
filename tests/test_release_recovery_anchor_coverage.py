"""Anchored recovery and ledger-coverage tests for issue #6020.

These use only injected fakes: no GitHub, production health, or database
access. The bounded explicit anchor keeps the 2026-11-25 release gap reachable
after it ages past the relative lookback, and coverage proof records the exact
source identity and ledger id for every qualifying deployed pull request.
"""

from __future__ import annotations

from datetime import UTC, datetime, timedelta
from urllib.parse import parse_qs, urlparse

import pytest

from scripts import release_recovery as recovery

DEPLOYED_SHA = "a" * 40
OLDER_SHA = "b" * 40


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


@pytest.mark.parametrize("command", ["select_sources", "verify_coverage"])
@pytest.mark.parametrize("merged", [False, True], ids=["no-merges", "not-deployed"])
def test_no_publishable_source_opens_no_database_connection(
    command: str, merged: bool, monkeypatch: pytest.MonkeyPatch
) -> None:
    """Neither a normal scan nor an explicit coverage check wakes an idle database."""
    calls: list[str] = []

    def unexpected_connection(dsn: str) -> None:
        calls.append(dsn)
        pytest.fail("recovery opened a database connection without a publishable source")

    monkeypatch.setenv("RELEASE_NEON_DATABASE_URL", "postgresql://fixture.invalid/test")
    monkeypatch.setattr(recovery, "ledger_connection", unexpected_connection)
    fn = recovery.select_sources if command == "select_sources" else recovery.verify_coverage
    summary = fn(
        "JoshCLWren/comic-pile",
        request_json=_pull_pages([_pull(4, "c" * 40)] if merged else []),
        fetch_revision=lambda: DEPLOYED_SHA,
        is_ancestor=lambda source, live: source == live,
    )
    assert summary["missing_count"] == 0
    assert calls == []

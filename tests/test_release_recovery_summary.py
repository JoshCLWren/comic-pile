"""Regression coverage for the release recovery discovery report (#6019)."""

from __future__ import annotations

import json
from datetime import UTC, datetime, timedelta
from pathlib import Path

import pytest

from scripts import release_recovery as recovery

REPOSITORY = "JoshCLWren/comic-pile"
DEPLOYED_SHA = "a" * 40
OLDER_SHA = "b" * 40
NEWER_SHA = "c" * 40
UNDEPLOYED_SHA = "d" * 40


def _pull(number: int, sha: str, hours_ago: int) -> dict[str, object]:
    timestamp = (datetime.now(UTC) - timedelta(hours=hours_ago)).isoformat()
    return {
        "number": number,
        "title": f"Change {number}",
        "merged_at": timestamp,
        "updated_at": timestamp,
        "merge_commit_sha": sha,
        "base": {"ref": "main"},
    }


def _select(
    existing: list[tuple[int | None, str | None]],
) -> recovery.JsonObject:
    return recovery.select_sources(
        REPOSITORY,
        request_json=lambda url: [
            _pull(4, UNDEPLOYED_SHA, 4),
            _pull(3, NEWER_SHA, 1),
            _pull(2, DEPLOYED_SHA, 2),
            _pull(1, OLDER_SHA, 3),
        ],
        fetch_revision=lambda: DEPLOYED_SHA,
        is_ancestor=lambda sha, live: sha != UNDEPLOYED_SHA,
        lookup=lambda repository, numbers, shas: existing,
    )


def test_summary_lists_all_missing_deployed_identities_oldest_first() -> None:
    """A selected source does not hide the remaining missing sources."""
    summary = _select([(2, DEPLOYED_SHA)])
    assert summary["needed"] is True
    assert summary["pr_number"] == 1
    assert summary["missing_count"] == 2
    assert summary["missing_sources"] == [
        {"pr_number": 1, "merge_sha": OLDER_SHA},
        {"pr_number": 3, "merge_sha": NEWER_SHA},
    ]


def test_summary_reports_explicit_empty_list_when_nothing_is_missing() -> None:
    """No missing sources is a successful discovery, not an unknown result."""
    summary = _select([(1, OLDER_SHA), (2, DEPLOYED_SHA), (3, NEWER_SHA)])
    assert summary["needed"] is False
    assert summary["missing_count"] == 0
    assert summary["missing_sources"] == []


def test_failed_selection_preserves_verified_missing_source_identities() -> None:
    """A provenance conflict must fail closed without losing discovery evidence."""
    with pytest.raises(recovery.SelectionError, match="provenance conflict") as error:
        _select([(1, "e" * 40), (2, DEPLOYED_SHA)])
    summary = error.value.summary
    assert "needed" not in summary
    assert summary["missing_count"] == 2
    assert summary["missing_sources"] == [
        {"pr_number": 1, "merge_sha": OLDER_SHA},
        {"pr_number": 3, "merge_sha": NEWER_SHA},
    ]


def test_coverage_summary_records_merge_sha_deployed_revision_and_ledger_id(
    tmp_path: Path,
) -> None:
    """A zero-missing coverage report still proves the qualifying rows."""
    coverage = recovery.verify_coverage(
        REPOSITORY,
        since=datetime(2026, 11, 25, 20, 20, tzinfo=UTC),
        request_json=lambda url: [_pull(1, OLDER_SHA, 1)],
        fetch_revision=lambda: DEPLOYED_SHA,
        is_ancestor=lambda sha, live: True,
        lookup=lambda repository, numbers, shas: [(2227, 1, OLDER_SHA)],
    )
    assert coverage["missing_count"] == 0
    assert coverage["covered_sources"] == [
        {"pr_number": 1, "merge_sha": OLDER_SHA, "ledger_id": 2227}
    ]

    markdown = tmp_path / "coverage.md"
    recovery._write_coverage_markdown(coverage, markdown)
    text = markdown.read_text(encoding="utf-8")
    assert DEPLOYED_SHA in text
    assert OLDER_SHA in text
    assert "2227" in text
    assert "Still missing: 0" in text
    assert "2026-11-25T20:20:00+00:00" in text


def test_missing_sources_output_is_single_line_json(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """The workflow receives parseable JSON, not Python repr or multiline data."""
    output = tmp_path / "outputs"
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))
    summary = _select([(2, DEPLOYED_SHA)])
    recovery._write_outputs(summary)
    values = dict(line.split("=", 1) for line in output.read_text().splitlines())
    assert values["needed"] == "true"
    assert json.loads(values["missing_sources"]) == summary["missing_sources"]

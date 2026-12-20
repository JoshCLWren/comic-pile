"""Deploy recovery reuses the merge-time release candidate (#7436).

Injected fakes only: no GitHub or database call.
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from scripts import release_candidate_reuse as reuse

REPO = "acme/widgets"
PR = 7436
MERGE_SHA = "2" * 40
API = "https://api.github.com/repos/acme/widgets"


def _artifact(run_id: int, created: str, *, expired: bool = False, name: str = "") -> dict:
    return {
        "name": name or reuse.artifact_name(PR),
        "expired": expired,
        "created_at": created,
        "workflow_run": {"id": run_id},
    }


def _api(artifacts: list[dict], runs: dict[int, dict]) -> reuse.FetchJson:
    def fetch(url: str) -> object:
        if url.startswith(f"{API}/actions/artifacts?"):
            assert f"name={reuse.artifact_name(PR)}" in url
            return {"artifacts": artifacts}
        if url.startswith(f"{API}/actions/runs/"):
            return runs[int(url.rsplit("/", 1)[1])]
        if url == f"{API}/pulls/{PR}":
            return {
                "number": PR,
                "merged_at": "2026-12-20T08:00:00Z",
                "merge_commit_sha": MERGE_SHA,
                "title": "Reader change",
                "base": {"ref": "main"},
            }
        raise AssertionError(url)

    return fetch


MERGE_RUN = {"path": reuse.WORKFLOW_PATH, "event": "pull_request_target"}
DISPATCH_RUN = {"path": reuse.WORKFLOW_PATH, "event": "workflow_dispatch"}
OTHER_WORKFLOW = {"path": ".github/workflows/other.yml", "event": "pull_request_target"}


def test_find_picks_the_newest_merge_time_run() -> None:
    """Find returns the newest merge-time run that holds the candidate."""
    api = _api(
        [
            _artifact(11, "2026-12-20T08:01:00Z"),
            _artifact(12, "2026-12-20T08:05:00Z"),
        ],
        {11: MERGE_RUN, 12: MERGE_RUN},
    )
    assert reuse.find_merge_time_run(REPO, PR, request_json=api) == "12"


def test_find_skips_expired_current_and_foreign_runs() -> None:
    """Find ignores expired artifacts, this run, and runs of other events or workflows."""
    api = _api(
        [
            _artifact(20, "2026-12-20T09:00:00Z", expired=True),
            _artifact(21, "2026-12-20T08:59:00Z"),
            _artifact(22, "2026-12-20T08:58:00Z"),
            _artifact(23, "2026-12-20T08:57:00Z"),
            _artifact(24, "2026-12-20T08:56:00Z", name="release-writer-candidate-pr-1"),
            _artifact(25, "2026-12-20T08:00:00Z"),
        ],
        {21: MERGE_RUN, 22: DISPATCH_RUN, 23: OTHER_WORKFLOW, 25: MERGE_RUN},
    )
    assert reuse.find_merge_time_run(REPO, PR, current_run_id="21", request_json=api) == "25"


def test_find_returns_none_without_a_usable_artifact() -> None:
    """Find returns None when no artifact can be reused."""
    assert reuse.find_merge_time_run(REPO, PR, request_json=_api([], {})) is None
    assert (
        reuse.find_merge_time_run(
            REPO, PR, request_json=_api([_artifact(30, "x")], {30: DISPATCH_RUN})
        )
        is None
    )


def _candidate(tmp_path: Path, **overrides: object) -> Path:
    record = {
        "source_repository": REPO,
        "source_pr_number": PR,
        "source_merge_sha": MERGE_SHA,
        "title": "Reader change",
    }
    record.update(overrides)
    folder = tmp_path / "download"
    folder.mkdir()
    (folder / reuse.CANDIDATE_FILE).write_text(json.dumps(record), encoding="utf-8")
    return folder


def test_adopt_stages_a_matching_candidate(tmp_path: Path) -> None:
    """Adopt copies a candidate whose source matches the merged pull request."""
    folder = _candidate(tmp_path)
    stage = tmp_path / "stage" / "candidate.json"
    assert reuse.adopt_candidate(
        folder, stage, repository=REPO, pr_number=PR, request_json=_api([], {})
    )
    assert json.loads(stage.read_text(encoding="utf-8"))["source_pr_number"] == PR


@pytest.mark.parametrize(
    "overrides",
    [
        {"source_repository": "acme/other"},
        {"source_pr_number": PR + 1},
        {"source_pr_number": True},
        {"source_merge_sha": "3" * 40},
    ],
)
def test_adopt_rejects_a_candidate_for_another_source(
    tmp_path: Path, overrides: dict[str, object]
) -> None:
    """Adopt refuses a candidate for another repository, pull request or merge."""
    folder = _candidate(tmp_path, **overrides)
    stage = tmp_path / "stage" / "candidate.json"
    assert not reuse.adopt_candidate(
        folder, stage, repository=REPO, pr_number=PR, request_json=_api([], {})
    )
    assert not stage.exists()


def test_adopt_rejects_missing_broken_or_oversized_files(tmp_path: Path) -> None:
    """Adopt refuses a missing, unreadable or oversized candidate file."""
    stage = tmp_path / "stage.json"
    empty = tmp_path / "empty"
    empty.mkdir()
    assert not reuse.adopt_candidate(empty, stage, repository=REPO, pr_number=PR)
    broken = tmp_path / "broken"
    broken.mkdir()
    (broken / reuse.CANDIDATE_FILE).write_text("{not json", encoding="utf-8")
    assert not reuse.adopt_candidate(broken, stage, repository=REPO, pr_number=PR)
    big = tmp_path / "big"
    big.mkdir()
    (big / reuse.CANDIDATE_FILE).write_text(" " * (reuse.MAX_CANDIDATE_BYTES + 1), encoding="utf-8")
    assert not reuse.adopt_candidate(big, stage, repository=REPO, pr_number=PR)
    assert not stage.exists()


def test_main_never_fails_the_run_on_doubt(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    """Both subcommands fall back to a fresh note instead of failing the run."""
    output = tmp_path / "output.txt"
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))

    def down(*args: object, **kwargs: object) -> str:
        raise reuse.RecoveryError("GitHub API unavailable")

    monkeypatch.setattr(reuse, "find_merge_time_run", down)
    monkeypatch.setattr(reuse, "adopt_candidate", down)
    assert reuse.main(["find", "--repository", REPO, "--pr", str(PR)]) == 0
    assert (
        reuse.main(
            [
                "adopt",
                "--repository",
                REPO,
                "--pr",
                str(PR),
                "--candidate-dir",
                str(tmp_path),
                "--stage-file",
                str(tmp_path / "s.json"),
            ]
        )
        == 0
    )
    assert output.read_text(encoding="utf-8") == "run_id=\nreused=false\n"

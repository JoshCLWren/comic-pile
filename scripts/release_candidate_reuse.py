#!/usr/bin/env python3
"""Reuse the merge-time release candidate when recovery publishes it later.

Issue #7436: the merge-time Release writer run generates the candidate note,
then waits when production does not contain the merge yet. After the deploy,
recovery dispatches one exact-PR writer run. Without reuse, that run calls
the model again for the same pull request.

The merge-time run uploads its candidate as the artifact
``release-writer-candidate-pr-<number>``. This module lets the dispatched run
take that candidate instead of generating a new one:

``find``
    List the artifacts with that exact name. Keep the newest one that has not
    expired and that comes from a ``pull_request_target`` run of
    ``release-writer.yml`` other than the current run. Emit its run id.
``adopt``
    Validate the downloaded candidate against the pull request (repository,
    number and merge SHA), then copy it to the stage file. Any doubt emits
    ``reused=false`` and the model generates a new candidate, as before.

Reuse never skips a gate. The persist job still re-proves deployment, grounds
test-only diffs, and validates the record before the publisher writes it.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import sys
import urllib.parse
from pathlib import Path

if __package__:
    from .release_recovery_core import (
        GITHUB_API_BASE,
        MAX_CANDIDATE_BYTES,
        FetchJson,
        JsonObject,
        RecoveryError,
        _fetch_one,
        _github_request,
        _repository_parts,
    )
else:  # `python scripts/release_candidate_reuse.py` from the repository root
    from release_recovery_core import (
        GITHUB_API_BASE,
        MAX_CANDIDATE_BYTES,
        FetchJson,
        JsonObject,
        RecoveryError,
        _fetch_one,
        _github_request,
        _repository_parts,
    )

WORKFLOW_PATH = ".github/workflows/release-writer.yml"
MERGE_EVENT = "pull_request_target"
CANDIDATE_FILE = "candidate.json"


def artifact_name(pr_number: int) -> str:
    """Return the per-PR candidate artifact name.

    Args:
        pr_number: Merged pull request number.

    Returns:
        The artifact name the merge-time run uploads.
    """
    return f"release-writer-candidate-pr-{pr_number}"


def find_merge_time_run(
    repository: str,
    pr_number: int,
    *,
    current_run_id: str = "",
    request_json: FetchJson = _github_request,
) -> str | None:
    """Find the merge-time writer run whose candidate this run can reuse.

    Args:
        repository: ``owner/name`` repository identifier.
        pr_number: Merged pull request number.
        current_run_id: This run's id, never selected.
        request_json: Injectable GitHub JSON loader.

    Returns:
        The run id as text, or ``None`` when no usable artifact exists.
    """
    if pr_number < 1:
        raise RecoveryError("--pr must be positive")
    owner, name = _repository_parts(repository)
    query = urllib.parse.urlencode({"name": artifact_name(pr_number), "per_page": 30})
    listing = request_json(f"{GITHUB_API_BASE}/repos/{owner}/{name}/actions/artifacts?{query}")
    artifacts = listing.get("artifacts") if isinstance(listing, dict) else None
    if not isinstance(artifacts, list):
        return None
    usable = [
        item
        for item in artifacts
        if isinstance(item, dict)
        and item.get("name") == artifact_name(pr_number)
        and item.get("expired") is False
        and isinstance(item.get("workflow_run"), dict)
        and isinstance(item["workflow_run"].get("id"), int)
        and str(item["workflow_run"]["id"]) != current_run_id
    ]
    usable.sort(key=lambda item: str(item.get("created_at") or ""), reverse=True)
    for item in usable:
        run_id = item["workflow_run"]["id"]
        run = request_json(f"{GITHUB_API_BASE}/repos/{owner}/{name}/actions/runs/{run_id}")
        if (
            isinstance(run, dict)
            and run.get("path") == WORKFLOW_PATH
            and run.get("event") == MERGE_EVENT
        ):
            return str(run_id)
    return None


def adopt_candidate(
    candidate_dir: Path,
    stage_file: Path,
    *,
    repository: str,
    pr_number: int,
    request_json: FetchJson = _github_request,
) -> bool:
    """Validate a downloaded candidate and stage it for the persist job.

    Args:
        candidate_dir: Directory the artifact was downloaded into.
        stage_file: Stage file the upload step publishes.
        repository: ``owner/name`` repository identifier.
        pr_number: Merged pull request number.
        request_json: Injectable GitHub JSON loader.

    Returns:
        ``True`` when the candidate was staged, ``False`` on any doubt.
    """
    path = candidate_dir / CANDIDATE_FILE
    if not path.is_file() or path.stat().st_size > MAX_CANDIDATE_BYTES:
        return False
    try:
        payload = json.loads(path.read_text(encoding="utf-8"))
    except OSError, UnicodeDecodeError, json.JSONDecodeError:
        return False
    if not _matches_source(payload, repository, pr_number, request_json):
        return False
    stage_file.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(path, stage_file)
    return True


def _matches_source(
    payload: object,
    repository: str,
    pr_number: int,
    request_json: FetchJson,
) -> bool:
    if not isinstance(payload, dict):
        return False
    record: JsonObject = payload
    number = record.get("source_pr_number")
    if record.get("source_repository") != repository:
        return False
    if not isinstance(number, int) or isinstance(number, bool) or number != pr_number:
        return False
    source = _fetch_one(repository, pr_number, request_json)
    return record.get("source_merge_sha") == source.merge_commit_sha


def _write_output(key: str, value: str) -> None:
    destination = os.getenv("GITHUB_OUTPUT", "").strip()
    if destination:
        with Path(destination).open("a", encoding="utf-8") as handle:
            handle.write(f"{key}={value}\n")
    print(f"{key}={value}")


def main(argv: list[str] | None = None) -> int:
    """Run ``find`` or ``adopt``. Doubt never fails the run; it skips reuse."""
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    find = commands.add_parser("find")
    find.add_argument("--repository", required=True)
    find.add_argument("--pr", required=True, type=int)
    adopt = commands.add_parser("adopt")
    adopt.add_argument("--repository", required=True)
    adopt.add_argument("--pr", required=True, type=int)
    adopt.add_argument("--candidate-dir", required=True, type=Path)
    adopt.add_argument("--stage-file", required=True, type=Path)
    args = parser.parse_args(argv)
    try:
        if args.command == "find":
            run_id = find_merge_time_run(
                args.repository,
                args.pr,
                current_run_id=os.getenv("GITHUB_RUN_ID", "").strip(),
            )
            _write_output("run_id", run_id or "")
            return 0
        reused = adopt_candidate(
            args.candidate_dir,
            args.stage_file,
            repository=args.repository,
            pr_number=args.pr,
        )
    except (RecoveryError, OSError, ValueError) as exc:
        print(f"::notice::merge-time candidate reuse unavailable ({exc}); the model runs")
        if args.command == "find":
            _write_output("run_id", "")
        else:
            _write_output("reused", "false")
        return 0
    _write_output("reused", "true" if reused else "false")
    return 0


if __name__ == "__main__":
    sys.exit(main())

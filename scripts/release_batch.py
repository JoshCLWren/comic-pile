#!/usr/bin/env python3
"""Publish the stored candidates of one deploy with one database connection (#7623).

Recovery used to dispatch one writer run per missing release row. Each run
opened its own production connection. The merge-time runs already stored a
candidate for most of those pull requests, so one publisher can write them all.

``collect``
    For each missing deployed source, take its merge-time candidate artifact.
    Report the first source that has none, so recovery can dispatch the normal
    exact-PR writer for it. This step needs no database credential.
``prepare``
    Re-prove deployment, ground test-only diffs and validate each candidate.
    Write the accepted records to one array file. This step runs before the
    database credential is loaded.
"""

from __future__ import annotations

import argparse
import importlib
import json
import os
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path

if __package__:
    from . import release_recovery
    from .release_candidate_reuse import adopt_candidate, artifact_name, find_merge_time_run
    from .release_recovery_core import RecoveryError
else:  # `python scripts/release_batch.py` from the repository root
    import release_recovery
    from release_candidate_reuse import adopt_candidate, artifact_name, find_merge_time_run
    from release_recovery_core import RecoveryError

# Bounds GitHub API use for one recovery. The next sweep takes the rest.
BATCH_LIMIT = 20
# Stay below the publisher's 1 MiB limit for one candidate file.
MAX_BATCH_BYTES = 1_000_000

FindRun = Callable[[str, int], str | None]
Download = Callable[[str, str, int, Path], None]
Adopt = Callable[[Path, Path, str, int], bool]
Check = Callable[[str, int, Path], None]
Validate = Callable[[dict[str, object], str, int], dict[str, object]]

_DOUBT = (RecoveryError, OSError, ValueError, subprocess.SubprocessError)


def _find_run(repository: str, pr_number: int) -> str | None:
    return find_merge_time_run(
        repository, pr_number, current_run_id=os.getenv("GITHUB_RUN_ID", "").strip()
    )


def _download(repository: str, run_id: str, pr_number: int, target: Path) -> None:
    subprocess.run(
        ["gh", "run", "download", run_id, "--repo", repository]
        + ["--name", artifact_name(pr_number), "--dir", str(target)],
        check=True,
        timeout=120,
    )


def _adopt(candidate_dir: Path, stage_file: Path, repository: str, pr_number: int) -> bool:
    return adopt_candidate(candidate_dir, stage_file, repository=repository, pr_number=pr_number)


def collect(
    repository: str,
    missing: list[dict[str, object]],
    out_dir: Path,
    *,
    limit: int = BATCH_LIMIT,
    find_run: FindRun = _find_run,
    download: Download = _download,
    adopt: Adopt = _adopt,
) -> tuple[list[int], int | None]:
    """Gather the stored candidates for the missing sources.

    Args:
        repository: ``owner/name`` repository identifier.
        missing: Missing sources from recovery selection, oldest first.
        out_dir: Directory that receives ``candidates/<pr>.json``.
        limit: Largest number of sources to handle in this run.
        find_run: Locates the merge-time run of a pull request.
        download: Downloads that run's candidate artifact.
        adopt: Validates a download and copies it to its stage file.

    Returns:
        The collected PR numbers, and the first PR without a usable candidate.
    """
    collected: list[int] = []
    uncovered: int | None = None
    (out_dir / "candidates").mkdir(parents=True, exist_ok=True)
    for item in missing[:limit]:
        number = item.get("pr_number")
        if not isinstance(number, int) or isinstance(number, bool) or number < 1:
            raise RecoveryError("missing sources must carry a positive pr_number")
        try:
            run_id = find_run(repository, number)
            usable = False
            if run_id:
                download_dir = out_dir / "downloads" / str(number)
                download(repository, run_id, number, download_dir)
                stage = out_dir / "candidates" / f"{number}.json"
                usable = adopt(download_dir, stage, repository, number)
        except _DOUBT as exc:
            print(f"::notice::stored candidate for PR #{number} is unavailable ({exc})")
            usable = False
        if usable:
            collected.append(number)
        elif uncovered is None:
            uncovered = number
    return collected, uncovered


def _check(repository: str, pr_number: int, candidate: Path) -> None:
    """Re-prove deployment and ground a test-only diff, as one persist run does."""
    source = release_recovery._fetch_one(repository, pr_number)
    release_recovery.verify_deployed(source.merge_commit_sha)
    grounded, rewritten = release_recovery.ground_candidate(
        release_recovery._load_candidate(candidate),
        repository=repository,
        pr_number=pr_number,
        changed_files=release_recovery._changed_files,
    )
    if rewritten:
        candidate.write_text(json.dumps(grounded), encoding="utf-8")


def _validate(record: dict[str, object], repository: str, pr_number: int) -> dict[str, object]:
    # The Rotisserie overlay installs the publisher, so import it only here.
    publisher = importlib.import_module("scripts.release_neon_publish")
    return publisher._validate_record(record, repository, pr_number)


def prepare(
    repository: str,
    in_dir: Path,
    out_file: Path,
    *,
    check: Check = _check,
    validate: Validate = _validate,
) -> tuple[list[int], list[int]]:
    """Write every accepted candidate to one array file for the publisher.

    One bad candidate must not block the others, so each one is checked alone.

    Args:
        repository: ``owner/name`` repository identifier.
        in_dir: Directory holding ``<pr>.json`` candidate files.
        out_file: Array file for the publisher.
        check: Deployment proof and test-only grounding.
        validate: The publisher's own record validation.

    Returns:
        The accepted PR numbers and the rejected PR numbers.
    """
    records: list[object] = []
    accepted: list[int] = []
    rejected: list[int] = []
    for path in sorted(in_dir.glob("*.json"), key=lambda item: int(item.stem)):
        number = int(path.stem)
        try:
            check(repository, number, path)
            record = json.loads(path.read_text(encoding="utf-8"))
            validate(record, repository, number)
        except _DOUBT as exc:
            print(f"::error::candidate for PR #{number} was not published: {exc}")
            rejected.append(number)
            continue
        if len(json.dumps([*records, record]).encode()) > MAX_BATCH_BYTES:
            print(f"::notice::PR #{number} and later candidates wait for the next recovery")
            break
        records.append(record)
        accepted.append(number)
    out_file.parent.mkdir(parents=True, exist_ok=True)
    out_file.write_text(json.dumps(records), encoding="utf-8")
    return accepted, rejected


def _write_output(key: str, value: object) -> None:
    destination = os.getenv("GITHUB_OUTPUT", "").strip()
    if destination:
        with Path(destination).open("a", encoding="utf-8") as handle:
            handle.write(f"{key}={value}\n")
    print(f"{key}={value}")


def main(argv: list[str] | None = None) -> int:
    """Run ``collect`` or ``prepare``."""
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    gather = commands.add_parser("collect")
    gather.add_argument("--repository", required=True)
    gather.add_argument("--missing", required=True, help="JSON list of missing sources")
    gather.add_argument("--out", required=True, type=Path)
    ready = commands.add_parser("prepare")
    ready.add_argument("--repository", required=True)
    ready.add_argument("--in", required=True, type=Path, dest="in_dir")
    ready.add_argument("--out", required=True, type=Path)
    args = parser.parse_args(argv)
    if args.command == "collect":
        collected, uncovered = collect(args.repository, json.loads(args.missing), args.out)
        _write_output("count", len(collected))
        _write_output("uncovered_pr", uncovered or "")
        return 0
    accepted, rejected = prepare(args.repository, args.in_dir, args.out)
    _write_output("count", len(accepted))
    _write_output("rejected", ",".join(str(number) for number in rejected))
    return 0


if __name__ == "__main__":
    sys.exit(main())

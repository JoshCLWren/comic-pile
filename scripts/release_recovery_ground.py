# ruff: noqa: E402, F401, F403, F405
"""Release recovery helper module."""
from __future__ import annotations

import sys
from pathlib import Path
_ROOT = Path(__file__).resolve().parents[1]
if str(_ROOT) not in sys.path:
    sys.path.insert(0, str(_ROOT))

from scripts.release_recovery_common import (
    AncestorCheck,
    Callable,
    CoverageLookup,
    DEFAULT_LOOKBACK_HOURS,
    DISCOVERY_PAGE_SIZE,
    FetchJson,
    GITHUB_API_BASE,
    JsonObject,
    LedgerLookup,
    MAX_ANCHOR_AGE_HOURS,
    MAX_ANCHOR_DISCOVERY_PAGES,
    MAX_CANDIDATE_BYTES,
    MAX_DISCOVERY_PAGES,
    MAX_LOOKBACK_HOURS,
    NATIVE_BUILD_PACKAGE,
    PRODUCTION_HEALTH_URL,
    Path,
    RecoveryError,
    SHA_PATTERN,
    SelectionError,
    Sequence,
    Source,
    TEST_DIRECTORY_SEGMENTS,
    TEST_FILE_PATTERN,
    UTC,
    _ROOT,
    _as_object,
    _parse_timestamp,
    annotations,
    argparse,
    copy,
    dataclass,
    datetime,
    importlib,
    json,
    os,
    parse_anchor,
    re,
    subprocess,
    sys,
    timedelta,
    urllib,
)  # noqa: F401
from scripts.release_recovery_github import (
    _discover,
    _fetch_one,
    _github_request,
    _read_json,
    _read_url_json,
    _repository_parts,
    _source_from_pull,
    deployed_sources,
    fetch_production_revision,
    git_is_ancestor,
    production_revision,
    verify_deployed,
)  # noqa: F401

def is_test_file(filename: str) -> bool:
    """Recognize conventional automated-test paths without product heuristics.

    Args:
        filename: Changed file path from the merged diff.

    Returns:
        ``True`` when the path is an automated test file.
    """
    parts = [part for part in filename.split("/") if part]
    if not parts:
        return False
    if TEST_DIRECTORY_SEGMENTS.intersection(parts[:-1]):
        return True
    return TEST_FILE_PATTERN.fullmatch(parts[-1]) is not None


def _changed_files(
    repository: str,
    number: int,
    request_json: FetchJson = _github_request,
) -> tuple[list[JsonObject], bool]:
    """Return a bounded changed-file response and whether it was complete.

    Args:
        repository: ``owner/name`` repository identifier.
        number: Pull request number.
        request_json: Injectable JSON loader.

    Returns:
        The changed-file objects and a completeness flag.
    """
    owner, name = _repository_parts(repository)
    query = urllib.parse.urlencode({"per_page": 100, "page": 1})
    result = request_json(
        f"{GITHUB_API_BASE}/repos/{owner}/{name}/pulls/{number}/files?{query}"
    )
    if not isinstance(result, list) or not all(isinstance(item, dict) for item in result):
        raise RecoveryError("GitHub changed-file response must be an object list")
    # The writer validates at most 100 files; never treat a truncated response
    # as proof that no product file changed.
    return result, len(result) < 100


def ground_candidate(
    payload: JsonObject,
    *,
    repository: str,
    pr_number: int,
    changed_files: Callable[[str, int], tuple[list[JsonObject], bool]],
) -> tuple[JsonObject, bool]:
    """Convert a complete test-only public candidate into an internal outcome.

    Args:
        payload: Staged release candidate.
        repository: ``owner/name`` repository identifier.
        pr_number: Selected pull request number.
        changed_files: Loader returning changed files and a completeness flag.

    Returns:
        The possibly rewritten candidate and whether it was rewritten.

    Raises:
        RecoveryError: The candidate does not match the selected source.
    """
    if payload.get("source_repository") != repository or payload.get(
        "source_pr_number"
    ) != pr_number:
        raise RecoveryError("candidate does not match the selected source")
    if (
        payload.get("visibility", "public") != "public"
        or payload.get("status", "published") != "published"
    ):
        return payload, False

    changed, complete = changed_files(repository, pr_number)
    filenames = [item.get("filename") for item in changed]
    if (
        not complete
        or not changed
        or not all(isinstance(name, str) and name for name in filenames)
        or not all(is_test_file(str(name)) for name in filenames)
    ):
        return payload, False

    grounded = copy.deepcopy(payload)
    reason = (
        "The complete merged diff changes only automated tests; "
        "no reader-facing product behavior changed."
    )
    grounded.update(
        {
            "category": "Internal",
            "title": f"Internal change (PR #{pr_number})",
            "summary": reason,
            "body": None,
            "visibility": "internal",
            "status": "published",
        }
    )
    provenance = grounded.get("provenance_json")
    if not isinstance(provenance, dict):
        raise RecoveryError("public candidate provenance must be an object")
    provenance.update(
        {
            "classification": "internal",
            "classification_reason": reason,
            "reason": reason,
            "reader_reachable": False,
            "user_visible_evidence": "",
            "internal_engineering_terms": ["test-only merged diff"],
        }
    )
    provenance.pop("reader_reachable_path", None)
    return grounded, True


def _write_outputs(outputs: JsonObject) -> None:
    """Write step outputs to ``GITHUB_OUTPUT`` and mirror them to stdout.

    Args:
        outputs: Mapping of output names to values.
    """
    rendered = {
        key: json.dumps(value, separators=(",", ":"))
        if isinstance(value, (bool, list))
        else ("" if value is None else str(value))
        for key, value in outputs.items()
    }
    destination = os.getenv("GITHUB_OUTPUT", "").strip()
    if destination:
        with Path(destination).open("a", encoding="utf-8") as output:
            for key, value in rendered.items():
                output.write(f"{key}={value}\n")
    print(json.dumps(rendered, sort_keys=True))


def _write_coverage_markdown(summary: JsonObject, path: Path) -> None:
    """Write a bounded coverage report for the workflow step summary.

    Args:
        summary: Coverage summary from :func:`verify_coverage`.
        path: Destination markdown file.
    """
    lines = [
        "## Release ledger coverage",
        "",
        f"- Deployed revision: `{summary['deployed_revision']}`",
        f"- Window anchor: {summary['anchor'] or 'relative lookback'}",
        f"- Qualifying deployed sources: {summary['deployed_candidates']}",
        f"- Ledger rows confirmed: {summary['covered_count']}",
        f"- Still missing: {summary['missing_count']}",
    ]
    covered = summary["covered_sources"]
    missing = summary["missing_sources"]
    if not isinstance(covered, list) or not isinstance(missing, list):
        raise RecoveryError("coverage summary lacks source lists")
    for item in covered:
        if isinstance(item, dict):
            lines.append(
                f"- PR #{item['pr_number']}, merge SHA `{item['merge_sha']}`, "
                f"ledger id {item['ledger_id']}"
            )
    for item in missing:
        if isinstance(item, dict):
            lines.append(
                f"- Missing PR #{item['pr_number']}, merge SHA `{item['merge_sha']}`"
            )
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def _load_candidate(path: Path) -> JsonObject:
    """Load a bounded staged candidate from disk.

    Args:
        path: Candidate JSON path.

    Returns:
        The candidate object.

    Raises:
        RecoveryError: The candidate is missing, oversized, or not an object.
    """
    if path.is_symlink() or not path.is_file() or path.stat().st_size > MAX_CANDIDATE_BYTES:
        raise RecoveryError("invalid or oversized release candidate")
    try:
        return _as_object(json.loads(path.read_text(encoding="utf-8")), "candidate")
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise RecoveryError("release candidate is not valid JSON") from exc



__all__ = [name for name in globals() if not name.startswith("__")]

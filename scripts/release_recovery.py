#!/usr/bin/env python3
"""Recover release notes for merged, deployed pull requests the writer missed.

The Release writer normally runs once per merged PR. A missed event, a failed
generation, or a failed Neon persistence step can strand a note permanently.
This module provides the bounded, event-driven recovery path:

``select``
    Read a bounded window of recently merged ``main`` pull requests, keep only
    merges contained in the live production revision, and emit the oldest one
    with no release-ledger row (or ``needed=false`` when nothing is missing).
``verify-deployed``
    Re-prove immediately before publication that the selected merge is still
    part of live production, so a rollback or a failed deploy is never
    announced.
``ground-candidate``
    Record a complete test-only merged diff as an internal outcome, so
    developer-only work neither reaches readers nor blocks recovery forever.
``verify-coverage``
    Confirm ledger coverage for every qualifying deployed source in a bounded
    window, recording the exact merge SHA, deployed revision, and ledger id.

Discovery is read-only, bounded (no schedule and no unbounded historical
rescan), and idempotent: the trusted publisher remains the only ledger writer
and treats a repeated source identity as a no-op.

Deployed-revision truth is owned by ``deployed_revision_verdict`` (alias API
= deployment truth, health identity = content truth, HEAD never evidence);
selection and publication require its ``publishable`` verdict.
"""

from __future__ import annotations

import argparse
import copy
import json
import os
import subprocess
import sys
import urllib.parse
from collections.abc import Callable, Sequence
from datetime import datetime
from pathlib import Path

if __package__:
    from .release_recovery_core import (
        DEFAULT_LOOKBACK_HOURS,
        DISCOVERY_PAGE_SIZE as DISCOVERY_PAGE_SIZE,
        GITHUB_API_BASE,
        MAX_ANCHOR_AGE_HOURS as MAX_ANCHOR_AGE_HOURS,
        MAX_ANCHOR_DISCOVERY_PAGES as MAX_ANCHOR_DISCOVERY_PAGES,
        MAX_CANDIDATE_BYTES,
        MAX_DISCOVERY_PAGES as MAX_DISCOVERY_PAGES,
        MAX_LOOKBACK_HOURS as MAX_LOOKBACK_HOURS,
        NATIVE_BUILD_PACKAGE as NATIVE_BUILD_PACKAGE,
        PRODUCTION_HEALTH_URL,
        SHA_PATTERN,
        TEST_DIRECTORY_SEGMENTS as TEST_DIRECTORY_SEGMENTS,
        TEST_FILE_PATTERN as TEST_FILE_PATTERN,
        AncestorCheck,
        CoverageLookup,
        FetchJson,
        JsonObject,
        LedgerLookup,
        RecoveryError,
        SelectionError,
        Source,
        _as_object as _as_object,
        _discover,
        _fetch_one,
        _github_request,
        _parse_timestamp as _parse_timestamp,
        _read_json as _read_json,
        _read_url_json as _read_url_json,
        _repository_parts,
        _source_from_pull as _source_from_pull,
        fetch_production_revision as fetch_production_revision,
        ledger_connection as ledger_connection,
        parse_anchor,
        production_revision as production_revision,
    )
    from .deployed_revision import (
        DeployedRevisionVerdict,
        FetchVerdict,
        fetch_deployed_revision_verdict,
        require_verdict_evidence,
        single_revision_verdict,
    )
    from .release_recovery_output import (
        _write_coverage_markdown as _write_coverage_markdown,
        _write_outputs as _write_outputs,
    )
else:  # `python scripts/release_recovery.py` from the repository root
    from release_recovery_core import (
        DEFAULT_LOOKBACK_HOURS,
        DISCOVERY_PAGE_SIZE as DISCOVERY_PAGE_SIZE,
        GITHUB_API_BASE,
        MAX_ANCHOR_AGE_HOURS as MAX_ANCHOR_AGE_HOURS,
        MAX_ANCHOR_DISCOVERY_PAGES as MAX_ANCHOR_DISCOVERY_PAGES,
        MAX_CANDIDATE_BYTES,
        MAX_DISCOVERY_PAGES as MAX_DISCOVERY_PAGES,
        MAX_LOOKBACK_HOURS as MAX_LOOKBACK_HOURS,
        NATIVE_BUILD_PACKAGE as NATIVE_BUILD_PACKAGE,
        PRODUCTION_HEALTH_URL,
        SHA_PATTERN,
        TEST_DIRECTORY_SEGMENTS as TEST_DIRECTORY_SEGMENTS,
        TEST_FILE_PATTERN as TEST_FILE_PATTERN,
        AncestorCheck,
        CoverageLookup,
        FetchJson,
        JsonObject,
        LedgerLookup,
        RecoveryError,
        SelectionError,
        Source,
        _as_object as _as_object,
        _discover,
        _fetch_one,
        _github_request,
        _parse_timestamp as _parse_timestamp,
        _read_json as _read_json,
        _read_url_json as _read_url_json,
        _repository_parts,
        _source_from_pull as _source_from_pull,
        fetch_production_revision as fetch_production_revision,
        ledger_connection as ledger_connection,
        parse_anchor,
        production_revision as production_revision,
    )
    from deployed_revision import (
        DeployedRevisionVerdict,
        FetchVerdict,
        fetch_deployed_revision_verdict,
        require_verdict_evidence,
        single_revision_verdict,
    )
    from release_recovery_output import (
        _write_coverage_markdown as _write_coverage_markdown,
        _write_outputs as _write_outputs,
    )


def _load_verdict(
    target: str | None,
    fetch_verdict: FetchVerdict | None,
    legacy_revision: Callable[[], str] | None,
    is_ancestor: AncestorCheck,
    health_url: str = PRODUCTION_HEALTH_URL,
) -> DeployedRevisionVerdict:
    """Resolve a verdict: injected, legacy, or the shared default loader."""
    if fetch_verdict is not None:
        return fetch_verdict(target)
    if legacy_revision is not None:
        return single_revision_verdict(target, legacy_revision(), is_ancestor=is_ancestor)
    return fetch_deployed_revision_verdict(target, health_url=health_url, is_ancestor=is_ancestor)


def git_is_ancestor(ancestor: str, descendant: str) -> bool:
    """Report whether one git commit is contained in another.

    Args:
        ancestor: Candidate merge commit SHA.
        descendant: Deployed revision SHA.

    Returns:
        ``True`` when the merge is in the deployed revision.

    Raises:
        RecoveryError: Git could not answer the ancestry question.
    """
    result = subprocess.run(
        ["git", "merge-base", "--is-ancestor", ancestor, descendant],
        check=False,
        capture_output=True,
        text=True,
        timeout=30,
    )
    if result.returncode == 0:
        return True
    if result.returncode == 1:
        return False
    raise RecoveryError(f"git ancestry check failed: {result.stderr.strip()[:300]}")


def deployed_sources(
    sources: Sequence[Source],
    live_sha: str,
    is_ancestor: AncestorCheck = git_is_ancestor,
) -> list[Source]:
    """Keep only merged PRs contained in the actual live production revision.

    Args:
        sources: Merged sources from a bounded discovery pass.
        live_sha: Deployed revision SHA.
        is_ancestor: Injectable ancestry check.

    Returns:
        Deployed sources in their original order.
    """
    return [source for source in sources if is_ancestor(source.merge_commit_sha, live_sha)]


def verify_deployed(
    merge_sha: str,
    *,
    health_url: str = PRODUCTION_HEALTH_URL,
    fetch_revision: Callable[[str], str] | None = None,
    fetch_verdict: FetchVerdict | None = None,
    is_ancestor: AncestorCheck = git_is_ancestor,
) -> str:
    """Re-prove a merge is live in production before using a database credential.

    Requires ``publishable`` from ``deployed_revision_verdict``: both alias
    and content revisions contain the merge (retained ancestry check).

    Args:
        merge_sha: Merge commit SHA being published.
        health_url: Production health URL for the default loader.
        fetch_revision: Legacy single-revision injection (tests only).
        fetch_verdict: Injectable shared-verdict loader.
        is_ancestor: Injectable ancestry check.

    Returns:
        The alias (deployed) revision SHA proven to contain the merge.

    Raises:
        RecoveryError: Evidence unavailable or a reader lacks the merge.
    """
    legacy = (lambda: fetch_revision(health_url)) if fetch_revision is not None else None
    verdict = _load_verdict(merge_sha, fetch_verdict, legacy, is_ancestor, health_url)
    if not verdict.publishable or verdict.alias_revision is None:
        raise RecoveryError(
            f"merge {merge_sha} is not contained in deployed revision "
            f"(alias_revision={verdict.alias_revision}, "
            f"content_revision={verdict.content_revision}, "
            f"evidence={'; '.join(verdict.evidence)})"
        )
    return verdict.alias_revision


def select_missing_source(
    sources: Sequence[Source],
    existing_rows: Sequence[tuple[int | None, str | None]],
) -> Source | None:
    """Select the oldest deployed source without a ledger row.

    Args:
        sources: Deployed merged sources ordered oldest first.
        existing_rows: ``(source_pr_number, source_merge_sha)`` ledger pairs.

    Returns:
        The oldest absent source, or ``None`` when every source is recorded.

    Raises:
        RecoveryError: Existing provenance is ambiguous for one source.
    """
    for source in sources:
        related = [
            row
            for row in existing_rows
            if row[0] == source.number or row[1] == source.merge_commit_sha
        ]
        if not related:
            return source
        if len(related) != 1 or related[0] != (source.number, source.merge_commit_sha):
            raise RecoveryError(f"release-ledger provenance conflict for PR #{source.number}")
    return None


def published_release_keys(payload: JsonObject | object) -> set[tuple[int, str]]:
    """Extract source identities from a public ``/api/v2/releases`` payload.

    The public endpoint is CDN-cached and does not require the production
    database credential. Rows without both source identifiers are ignored.

    Args:
        payload: JSON object returned by ``GET /api/v2/releases``.

    Returns:
        ``(source_pr_number, source_merge_sha)`` pairs present in the payload.
    """
    releases = payload.get("releases") if isinstance(payload, dict) else None
    if not isinstance(releases, list):
        return set()
    keys: set[tuple[int, str]] = set()
    for item in releases:
        if not isinstance(item, dict):
            continue
        number = item.get("source_pr_number")
        sha = item.get("source_merge_sha")
        if isinstance(number, int) and number > 0 and isinstance(sha, str) and SHA_PATTERN.fullmatch(sha):
            keys.add((number, sha))
    return keys


def missing_sources_from_keys(
    sources: Sequence[Source],
    published_keys: set[tuple[int, str]],
) -> list[Source]:
    """Return deployed sources missing from the public release ledger.

    This is a pure decision: no database connection, no credential.

    Args:
        sources: Deployed merged sources.
        published_keys: Known published ``(pr_number, merge_sha)`` identities.

    Returns:
        Sources whose exact identity is not present.
    """
    return [source for source in sources if (source.number, source.merge_commit_sha) not in published_keys]


def fetch_public_release_keys(
    base_url: str = "https://comic-pile.vercel.app/api/v2/releases",
    *,
    request_json: FetchJson = _read_url_json,
    limit: int = 100,
    max_pages: int = 20,
) -> set[tuple[int, str]]:
    """Collect published source identities from the public releases API.

    This reads the CDN-cached public endpoint and never touches the database.

    Args:
        base_url: Public releases endpoint URL.
        request_json: Injectable JSON fetcher.
        limit: Page size (server caps at 100).
        max_pages: Safety bound.

    Returns:
        Published ``(pr_number, merge_sha)`` identities.
    """
    keys: set[tuple[int, str]] = set()
    cursor: str | None = None
    for _ in range(max_pages):
        separator = "&" if "?" in base_url else "?"
        url = f"{base_url}{separator}limit={limit}"
        if cursor:
            url += f"&cursor={urllib.parse.quote(cursor)}"
        payload = request_json(url)
        if not isinstance(payload, dict):
            break
        keys.update(published_release_keys(payload))
        next_cursor = payload.get("next_cursor")
        if not isinstance(next_cursor, str) or not next_cursor:
            break
        cursor = next_cursor
    return keys


def publish_release_rows(
    rows: Sequence[JsonObject],
    *,
    dsn: str,
    connect: Callable[[str], object] = ledger_connection,
    publish_one: Callable[[object, JsonObject], object],
) -> JsonObject:
    """Publish release rows using one database connection.

    The connection is opened only when there is at least one row to write.
    A caller that decides "none" passes an empty list and touches no DB.

    Args:
        rows: Release row payloads to publish.
        dsn: Production Neon DSN.
        connect: Injectable connection opener (for tests).
        publish_one: Callable that writes one row using the open connection.

    Returns:
        Counts of published and skipped rows.
    """
    if not rows:
        return {"published": 0, "skipped": 0}
    published = 0
    with connect(dsn) as conn:
        for row in rows:
            publish_one(conn, row)
            published += 1
        commit = getattr(conn, "commit", None)
        if callable(commit):
            commit()
    return {"published": published, "skipped": 0}


def _lookup_existing_rows(
    repository: str,
    numbers: list[int],
    shas: list[str],
) -> list[tuple[int | None, str | None]]:
    """Read matching source identities from the ledger in a read-only transaction.

    Args:
        repository: ``owner/name`` repository identifier.
        numbers: Candidate pull request numbers.
        shas: Candidate merge commit SHAs.

    Returns:
        Existing ``(source_pr_number, source_merge_sha)`` pairs.

    Raises:
        RecoveryError: The DSN is missing or a row has invalid provenance.
    """
    dsn = os.getenv("RELEASE_NEON_DATABASE_URL", "").strip()
    if not dsn:
        raise RecoveryError("RELEASE_NEON_DATABASE_URL is required for ledger discovery")
    with ledger_connection(dsn) as connection, connection.cursor() as cursor:
        cursor.execute(
            """
            SELECT source_pr_number, source_merge_sha
            FROM releases
            WHERE source_repository = %s
              AND (
                  source_pr_number = ANY(%s::integer[])
                  OR source_merge_sha = ANY(%s::text[])
              )
            """,
            (repository, numbers, shas),
        )
        raw_rows = cursor.fetchall()
    rows: list[tuple[int | None, str | None]] = []
    for row in raw_rows:
        number, sha = row
        if (number is not None and (not isinstance(number, int) or isinstance(number, bool))) or (
            sha is not None and not isinstance(sha, str)
        ):
            raise RecoveryError("release-ledger lookup returned invalid source provenance")
        rows.append((number, sha))
    return rows


def select_sources(
    repository: str,
    *,
    since_hours: int = DEFAULT_LOOKBACK_HOURS,
    pr_number: int | None = None,
    since: datetime | None = None,
    request_json: FetchJson = _github_request,
    fetch_revision: Callable[[], str] | None = None,
    fetch_verdict: FetchVerdict | None = None,
    is_ancestor: AncestorCheck = git_is_ancestor,
    lookup: LedgerLookup = _lookup_existing_rows,
    published_keys: set[tuple[int, str]] | None = None,
) -> JsonObject:
    """Discover the oldest merged, deployed, unrecorded source.

    When ``published_keys`` is provided, coverage is decided from those public
    identities and no database lookup is performed.

    Args:
        repository: ``owner/name`` repository identifier.
        since_hours: Bounded discovery lookback in hours.
        pr_number: Restrict selection to one exact merged PR when supplied.
        since: Explicit bounded window anchor for an older, known gap.
        request_json: Injectable GitHub JSON loader.
        fetch_revision: Legacy single-revision injection (tests only).
        fetch_verdict: Injectable shared-verdict loader.
        is_ancestor: Injectable ancestry check.
        lookup: Injectable ledger provenance lookup.
        published_keys: Optional precomputed public release identities.

    Returns:
        A summary with ``needed`` and exact source identity outputs.
    """
    if pr_number is not None and pr_number < 1:
        raise RecoveryError("--pr must be positive")
    if since is not None and since.tzinfo is None:
        raise RecoveryError("recovery anchor must include a timezone")
    verdict = _load_verdict(None, fetch_verdict, fetch_revision, is_ancestor)
    require_verdict_evidence(verdict)
    if pr_number is not None:
        candidates = [_fetch_one(repository, pr_number, request_json)]
    else:
        candidates = _discover(
            repository, since_hours=since_hours, since=since, request_json=request_json
        )
    deployed = [
        s
        for s in candidates
        if verdict.is_publishable_for(s.merge_commit_sha, is_ancestor=is_ancestor)
    ]
    numbers = [source.number for source in deployed]
    shas = [source.merge_commit_sha for source in deployed]
    if published_keys is not None:
        existing_identities = {
            (source.number, source.merge_commit_sha)
            for source in deployed
            if (source.number, source.merge_commit_sha) in published_keys
        }
        existing = list(existing_identities)
    else:
        existing = lookup(repository, numbers, shas) if deployed else []
        existing_identities = set(existing)
    missing_sources = [
        {"pr_number": source.number, "merge_sha": source.merge_commit_sha}
        for source in deployed
        if (source.number, source.merge_commit_sha) not in existing_identities
    ]
    covered_sources = [
        {"pr_number": source.number, "merge_sha": source.merge_commit_sha}
        for source in deployed
        if (source.number, source.merge_commit_sha) in existing_identities
    ]
    summary: JsonObject = {
        "deployed_revision": verdict.alias_revision,
        "alias_revision": verdict.alias_revision,
        "content_revision": verdict.content_revision,
        "anchor": since.isoformat() if since is not None else None,
        "candidates": len(candidates),
        "deployed_candidates": len(deployed),
        "covered_count": len(covered_sources),
        "covered_sources": covered_sources,
        "missing_count": len(missing_sources),
        "missing_sources": missing_sources,
    }
    try:
        missing = select_missing_source(deployed, existing)
    except RecoveryError as exc:
        # The exact source identities are known even if conflicting ledger
        # provenance prevents selecting a safe source to dispatch.
        raise SelectionError(str(exc), summary) from exc
    summary.update(
        {
            "needed": missing is not None,
            "pr_number": missing.number if missing else None,
            "merge_sha": missing.merge_commit_sha if missing else None,
        }
    )
    return summary


def _lookup_coverage_rows(
    repository: str,
    numbers: list[int],
    shas: list[str],
) -> list[tuple[int | None, int | None, str | None]]:
    """Read ledger ids and source identities in a read-only transaction.

    Args:
        repository: ``owner/name`` repository identifier.
        numbers: Candidate pull request numbers.
        shas: Candidate merge commit SHAs.

    Returns:
        ``(ledger_id, source_pr_number, source_merge_sha)`` rows.

    Raises:
        RecoveryError: The DSN is missing or a row has invalid provenance.
    """
    dsn = os.getenv("RELEASE_NEON_DATABASE_URL", "").strip()
    if not dsn:
        raise RecoveryError("RELEASE_NEON_DATABASE_URL is required for ledger discovery")
    with ledger_connection(dsn) as connection, connection.cursor() as cursor:
        cursor.execute(
            """
            SELECT id, source_pr_number, source_merge_sha
            FROM releases
            WHERE source_repository = %s
              AND (
                  source_pr_number = ANY(%s::integer[])
                  OR source_merge_sha = ANY(%s::text[])
              )
            """,
            (repository, numbers, shas),
        )
        raw_rows = cursor.fetchall()
    rows: list[tuple[int | None, int | None, str | None]] = []
    for row in raw_rows:
        if len(row) != 3:
            raise RecoveryError("release-ledger coverage lookup returned invalid rows")
        row_id, number, sha = row
        if (
            (row_id is not None and (not isinstance(row_id, int) or isinstance(row_id, bool)))
            or (number is not None and (not isinstance(number, int) or isinstance(number, bool)))
            or (sha is not None and not isinstance(sha, str))
        ):
            raise RecoveryError("release-ledger coverage lookup returned invalid provenance")
        rows.append((row_id, number, sha))
    return rows


def verify_coverage(
    repository: str,
    *,
    since_hours: int = DEFAULT_LOOKBACK_HOURS,
    since: datetime | None = None,
    request_json: FetchJson = _github_request,
    fetch_revision: Callable[[], str] | None = None,
    fetch_verdict: FetchVerdict | None = None,
    is_ancestor: AncestorCheck = git_is_ancestor,
    lookup: CoverageLookup = _lookup_coverage_rows,
) -> JsonObject:
    """Confirm ledger coverage for every qualifying deployed source.

    The report records the exact merge SHA against the deployed revision and
    the ledger id for each covered entry, so a recovery run can prove which
    qualifying pull requests already have rows and which are still missing.

    Args:
        repository: ``owner/name`` repository identifier.
        since_hours: Bounded discovery lookback used without an explicit anchor.
        since: Explicit bounded window anchor.
        request_json: Injectable GitHub JSON loader.
        fetch_revision: Legacy single-revision injection (tests only).
        fetch_verdict: Injectable shared-verdict loader.
        is_ancestor: Injectable ancestry check.
        lookup: Injectable ledger coverage lookup.

    Returns:
        A coverage summary with deployed revision, exact source identities,
        ledger ids, and the still-missing list.

    Raises:
        RecoveryError: Ledger provenance conflicts or a bounded window failure.
    """
    if since is not None and since.tzinfo is None:
        raise RecoveryError("recovery anchor must include a timezone")
    verdict = _load_verdict(None, fetch_verdict, fetch_revision, is_ancestor)
    require_verdict_evidence(verdict)
    candidates = _discover(
        repository, since_hours=since_hours, since=since, request_json=request_json
    )
    deployed = [
        s
        for s in candidates
        if verdict.is_publishable_for(s.merge_commit_sha, is_ancestor=is_ancestor)
    ]
    numbers = [source.number for source in deployed]
    shas = [source.merge_commit_sha for source in deployed]
    rows = lookup(repository, numbers, shas) if deployed else []

    by_number: dict[int, list[tuple[int | None, int | None, str | None]]] = {}
    by_sha: dict[str, list[tuple[int | None, int | None, str | None]]] = {}
    for row in rows:
        _, number, sha = row
        if number is not None:
            by_number.setdefault(number, []).append(row)
        if sha is not None:
            by_sha.setdefault(sha, []).append(row)

    covered: list[JsonObject] = []
    missing: list[JsonObject] = []
    for source in deployed:
        related = list(
            dict.fromkeys(
                by_number.get(source.number, []) + by_sha.get(source.merge_commit_sha, [])
            )
        )
        exact = [
            row for row in related if row[1] == source.number and row[2] == source.merge_commit_sha
        ]
        if related and (len(exact) != 1 or len(related) != 1 or exact[0][0] is None):
            raise RecoveryError(f"release-ledger provenance conflict for PR #{source.number}")
        entry: JsonObject = {
            "pr_number": source.number,
            "merge_sha": source.merge_commit_sha,
        }
        if exact:
            covered.append({**entry, "ledger_id": exact[0][0]})
        else:
            missing.append(entry)

    return {
        "deployed_revision": verdict.alias_revision,
        "alias_revision": verdict.alias_revision,
        "content_revision": verdict.content_revision,
        "anchor": since.isoformat() if since is not None else None,
        "candidates": len(candidates),
        "deployed_candidates": len(deployed),
        "covered_count": len(covered),
        "covered_sources": covered,
        "missing_count": len(missing),
        "missing_sources": missing,
    }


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
    result = request_json(f"{GITHUB_API_BASE}/repos/{owner}/{name}/pulls/{number}/files?{query}")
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
    if (
        payload.get("source_repository") != repository
        or payload.get("source_pr_number") != pr_number
    ):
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


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)

    select_parser = subparsers.add_parser("select")
    select_parser.add_argument("--repository", required=True)
    select_parser.add_argument("--pr", type=int)
    select_parser.add_argument("--lookback-hours", type=int, default=DEFAULT_LOOKBACK_HOURS)
    select_parser.add_argument("--since")
    select_parser.add_argument("--health-url", default=PRODUCTION_HEALTH_URL)
    select_parser.add_argument("--summary-markdown", type=Path)
    select_parser.add_argument(
        "--public-releases-url",
        default="",
        help="When set, decide missing rows from this public releases endpoint instead of the ledger DB.",
    )

    coverage_parser = subparsers.add_parser("verify-coverage")
    coverage_parser.add_argument("--repository", required=True)
    coverage_parser.add_argument("--lookback-hours", type=int, default=DEFAULT_LOOKBACK_HOURS)
    coverage_parser.add_argument("--since")
    coverage_parser.add_argument("--health-url", default=PRODUCTION_HEALTH_URL)
    coverage_parser.add_argument("--summary-markdown", type=Path)

    verify_parser = subparsers.add_parser("verify-deployed")
    verify_parser.add_argument("--repository")
    verify_parser.add_argument("--pr", type=int)
    verify_parser.add_argument("--merge-sha")
    verify_parser.add_argument("--health-url", default=PRODUCTION_HEALTH_URL)

    ground_parser = subparsers.add_parser("ground-candidate")
    ground_parser.add_argument("--candidate", required=True, type=Path)
    ground_parser.add_argument("--repository", required=True)
    ground_parser.add_argument("--pr", required=True, type=int)
    return parser


def main() -> int:
    """Run one bounded release recovery operation."""
    args = _parser().parse_args()
    try:
        if args.command in ("select", "verify-coverage"):
            anchor = parse_anchor(args.since) if getattr(args, "since", None) else None

            def fetch_verdict(
                target_revision: str | None = None,
            ) -> DeployedRevisionVerdict:
                """Load the shared deployed-revision verdict for this run."""
                return fetch_deployed_revision_verdict(target_revision, health_url=args.health_url)

            if args.command == "select":
                published_keys = None
                public_url = getattr(args, "public_releases_url", "")
                if public_url:
                    published_keys = fetch_public_release_keys(public_url)
                summary = select_sources(
                    args.repository,
                    since_hours=args.lookback_hours,
                    pr_number=args.pr,
                    since=anchor,
                    fetch_verdict=fetch_verdict,
                    published_keys=published_keys,
                )
                if args.summary_markdown is not None:
                    _write_coverage_markdown(summary, args.summary_markdown)
            else:
                summary = verify_coverage(
                    args.repository,
                    since_hours=args.lookback_hours,
                    since=anchor,
                    fetch_verdict=fetch_verdict,
                )
                if args.summary_markdown is not None:
                    _write_coverage_markdown(summary, args.summary_markdown)
            _write_outputs(summary)
            return 0

        if args.command == "verify-deployed":
            if not args.repository and not args.merge_sha:
                raise RecoveryError("--repository --pr or --merge-sha is required")
            merge_sha = args.merge_sha
            if args.repository:
                if not args.pr or args.pr < 1:
                    raise RecoveryError("--pr must be positive with --repository")
                merge_sha = _fetch_one(args.repository, args.pr).merge_commit_sha
            if not isinstance(merge_sha, str) or SHA_PATTERN.fullmatch(merge_sha) is None:
                raise RecoveryError("a valid merge SHA is required")
            live_sha = verify_deployed(merge_sha, health_url=args.health_url)
            print(json.dumps({"merge_sha": merge_sha, "deployed_revision": live_sha}))
            return 0

        payload = _load_candidate(args.candidate)
        grounded, rewritten = ground_candidate(
            payload,
            repository=args.repository,
            pr_number=args.pr,
            changed_files=_changed_files,
        )
        if rewritten:
            args.candidate.write_text(
                json.dumps(grounded, indent=2, sort_keys=True) + "\n",
                encoding="utf-8",
            )
        print(json.dumps({"rewritten": rewritten}))
        return 0
    except RecoveryError as exc:
        if isinstance(exc, SelectionError):
            _write_outputs(exc.summary)
        print(f"release recovery failed: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())

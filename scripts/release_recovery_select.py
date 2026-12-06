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
            raise RecoveryError(
                f"release-ledger provenance conflict for PR #{source.number}"
            )
    return None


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
    # Imported lazily so discovery stays importable without the publisher's
    # database dependency; only the trusted recovery job installs psycopg.
    psycopg = importlib.import_module("psycopg")
    with psycopg.connect(
        dsn,
        connect_timeout=15,
        options="-c default_transaction_read_only=on",
    ) as connection, connection.cursor() as cursor:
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
            raise RecoveryError(
                "release-ledger lookup returned invalid source provenance"
            )
        rows.append((number, sha))
    return rows


def select_sources(
    repository: str,
    *,
    since_hours: int = DEFAULT_LOOKBACK_HOURS,
    pr_number: int | None = None,
    since: datetime | None = None,
    request_json: FetchJson = _github_request,
    fetch_revision: Callable[[], str] = fetch_production_revision,
    is_ancestor: AncestorCheck = git_is_ancestor,
    lookup: LedgerLookup = _lookup_existing_rows,
) -> JsonObject:
    """Discover the oldest merged, deployed, unrecorded source.

    Args:
        repository: ``owner/name`` repository identifier.
        since_hours: Bounded discovery lookback in hours.
        pr_number: Restrict selection to one exact merged PR when supplied.
        since: Explicit bounded window anchor for an older, known gap.
        request_json: Injectable GitHub JSON loader.
        fetch_revision: Injectable production revision loader.
        is_ancestor: Injectable ancestry check.
        lookup: Injectable ledger provenance lookup.

    Returns:
        A summary with ``needed`` and exact source identity outputs.
    """
    if pr_number is not None and pr_number < 1:
        raise RecoveryError("--pr must be positive")
    if since is not None and since.tzinfo is None:
        raise RecoveryError("recovery anchor must include a timezone")
    live_sha = fetch_revision()
    if pr_number is not None:
        candidates = [_fetch_one(repository, pr_number, request_json)]
    else:
        candidates = _discover(
            repository, since_hours=since_hours, since=since, request_json=request_json
        )
    deployed = deployed_sources(candidates, live_sha, is_ancestor)
    numbers = [source.number for source in deployed]
    shas = [source.merge_commit_sha for source in deployed]
    existing = lookup(repository, numbers, shas)
    existing_identities = set(existing)
    missing_sources = [
        {"pr_number": source.number, "merge_sha": source.merge_commit_sha}
        for source in deployed
        if (source.number, source.merge_commit_sha) not in existing_identities
    ]
    summary: JsonObject = {
        "deployed_revision": live_sha,
        "anchor": since.isoformat() if since is not None else None,
        "candidates": len(candidates),
        "deployed_candidates": len(deployed),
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



__all__ = [name for name in globals() if not name.startswith("__")]

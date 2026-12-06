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
    psycopg = importlib.import_module("psycopg")
    with psycopg.connect(
        dsn,
        connect_timeout=15,
        options="-c default_transaction_read_only=on",
    ) as connection, connection.cursor() as cursor:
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
            row_id is not None
            and (not isinstance(row_id, int) or isinstance(row_id, bool))
        ) or (
            number is not None and (not isinstance(number, int) or isinstance(number, bool))
        ) or (sha is not None and not isinstance(sha, str)):
            raise RecoveryError("release-ledger coverage lookup returned invalid provenance")
        rows.append((row_id, number, sha))
    return rows


def verify_coverage(
    repository: str,
    *,
    since_hours: int = DEFAULT_LOOKBACK_HOURS,
    since: datetime | None = None,
    request_json: FetchJson = _github_request,
    fetch_revision: Callable[[], str] = fetch_production_revision,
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
        fetch_revision: Injectable production revision loader.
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
    live_sha = fetch_revision()
    candidates = _discover(
        repository, since_hours=since_hours, since=since, request_json=request_json
    )
    deployed = deployed_sources(candidates, live_sha, is_ancestor)
    numbers = [source.number for source in deployed]
    shas = [source.merge_commit_sha for source in deployed]
    rows = lookup(repository, numbers, shas)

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
            row
            for row in related
            if row[1] == source.number and row[2] == source.merge_commit_sha
        ]
        if related and (len(exact) != 1 or len(related) != 1 or exact[0][0] is None):
            raise RecoveryError(
                f"release-ledger provenance conflict for PR #{source.number}"
            )
        entry: JsonObject = {
            "pr_number": source.number,
            "merge_sha": source.merge_commit_sha,
        }
        if exact:
            covered.append({**entry, "ledger_id": exact[0][0]})
        else:
            missing.append(entry)

    return {
        "deployed_revision": live_sha,
        "anchor": since.isoformat() if since is not None else None,
        "candidates": len(candidates),
        "deployed_candidates": len(deployed),
        "covered_count": len(covered),
        "covered_sources": covered,
        "missing_count": len(missing),
        "missing_sources": missing,
    }



__all__ = [name for name in globals() if not name.startswith("__")]

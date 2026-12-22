#!/usr/bin/env python3
"""Shared primitives for bounded, deployment-gated release recovery.

The constants, provenance types, bounded GitHub/health reads, and discovery
live here so the CLI entrypoint and the coverage verifier use one identical
implementation. This module is read-only; ledger reads open one read-only
connection only when called.
"""

from __future__ import annotations

import importlib
import json
import os
import re
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable
from dataclasses import dataclass
from datetime import UTC, datetime, timedelta
from typing import Protocol

PRODUCTION_HEALTH_URL = "https://comic-pile.vercel.app/api/v2/health"
LEDGER_CLIENT_APPLICATION_NAME = "comicpile-release-recovery"
GITHUB_API_BASE = "https://api.github.com"
NATIVE_BUILD_PACKAGE = "comicpile-vercel-native"
SHA_PATTERN = re.compile(r"[0-9a-f]{40}")
DEFAULT_LOOKBACK_HOURS = 72
MAX_LOOKBACK_HOURS = 168
# An explicit anchor keeps an older release gap (for example the 2026-11-25
# 20:20 UTC entry) reachable after it ages past the relative 168h window. The
# anchor is still bounded so recovery can never become an unbounded rescan.
MAX_ANCHOR_AGE_HOURS = 720
MAX_DISCOVERY_PAGES = 3
# An anchored window reaches further back and therefore needs a wider, still
# fixed page bound. 30 pages of 100 PRs covers the bounded 30-day horizon at
# this repository's observed merge volume.
MAX_ANCHOR_DISCOVERY_PAGES = 30
DISCOVERY_PAGE_SIZE = 100
MAX_CANDIDATE_BYTES = 32768
TEST_DIRECTORY_SEGMENTS = {"test", "tests", "tests_e2e", "__tests__"}
TEST_FILE_PATTERN = re.compile(
    r"(?:^test_.*\.py$|.*_test\.(?:py|rs|go)$|.*\.(?:test|spec)\.[cm]?[jt]sx?$)",
    re.IGNORECASE,
)

JsonObject = dict[str, object]
FetchJson = Callable[[str], object]
AncestorCheck = Callable[[str, str], bool]
LedgerLookup = Callable[
    [str, list[int], list[str]], list[tuple[int | None, str | None]]
]
CoverageLookup = Callable[
    [str, list[int], list[str]], list[tuple[int | None, int | None, str | None]]
]


class RecoveryError(RuntimeError):
    """A deployment, provenance, or ledger invariant prevented safe recovery."""


class SelectionError(RecoveryError):
    """Selection failed after the ledger discovery results became available."""

    def __init__(self, message: str, summary: JsonObject) -> None:
        """Preserve verified discovery results for the failed run's summary."""
        super().__init__(message)
        self.summary = summary


@dataclass(frozen=True)
class Source:
    """Exact merged pull-request identity used by the release ledger."""

    number: int
    merged_at: str
    merge_commit_sha: str
    title: str


def _as_object(value: object, label: str) -> JsonObject:
    """Narrow a decoded JSON value to an object.

    Args:
        value: Decoded JSON value.
        label: Human-readable label used in the error message.

    Returns:
        The JSON object.

    Raises:
        RecoveryError: The value is not a JSON object.
    """
    if not isinstance(value, dict):
        raise RecoveryError(f"{label} must be a JSON object")
    return value


def _parse_timestamp(value: str) -> datetime:
    """Parse a GitHub ISO-8601 timestamp that must carry a timezone.

    Args:
        value: GitHub ``merged_at``/``updated_at`` timestamp.

    Returns:
        The timestamp normalized to UTC.

    Raises:
        RecoveryError: The timestamp is malformed or timezone-naive.
    """
    try:
        parsed = datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError as exc:
        raise RecoveryError("GitHub timestamp is not ISO-8601") from exc
    if parsed.tzinfo is None:
        raise RecoveryError("GitHub timestamp must include a timezone")
    return parsed.astimezone(UTC)


def parse_anchor(value: str, *, now: datetime | None = None) -> datetime:
    """Parse a bounded, timezone-aware recovery window anchor.

    A relative lookback cannot reach an older, already-identified gap once it
    ages past ``MAX_LOOKBACK_HOURS``. An explicit anchor removes that clock
    dependency while the maximum age keeps discovery bounded.

    Args:
        value: ISO-8601 timestamp supplied by the operator.
        now: Injectable current time for deterministic validation.

    Returns:
        The anchor normalized to UTC.

    Raises:
        RecoveryError: The anchor is malformed, naive, in the future, or older
            than the bounded recovery horizon.
    """
    try:
        anchor = _parse_timestamp(value)
    except RecoveryError as exc:
        raise RecoveryError("recovery anchor must be an ISO-8601 timestamp") from exc
    reference = datetime.now(UTC) if now is None else now
    if reference.tzinfo is None:
        raise RecoveryError("recovery anchor clock must include a timezone")
    reference = reference.astimezone(UTC)
    if anchor > reference:
        raise RecoveryError("recovery anchor must not be in the future")
    if reference - anchor > timedelta(hours=MAX_ANCHOR_AGE_HOURS):
        raise RecoveryError(
            f"recovery anchor must be within {MAX_ANCHOR_AGE_HOURS} hours"
        )
    return anchor


def _read_json(request: urllib.request.Request, source: str) -> object:
    """Perform one bounded JSON GET.

    Args:
        request: Fully prepared request.
        source: Safe, human-readable request kind.

    Returns:
        The decoded JSON payload.

    Raises:
        RecoveryError: The request failed or did not return valid JSON.
    """
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.loads(response.read().decode())
    except urllib.error.HTTPError as exc:
        raise RecoveryError(f"{source} request failed: HTTP {exc.code}") from exc
    except (urllib.error.URLError, TimeoutError) as exc:
        raise RecoveryError(f"{source} request failed: {type(exc).__name__}") from exc
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise RecoveryError(f"{source} returned invalid JSON") from exc


def _read_url_json(url: str) -> object:
    """Read one JSON document from an absolute URL.

    Args:
        url: Absolute HTTP URL.

    Returns:
        The decoded JSON payload.
    """
    return _read_json(
        urllib.request.Request(url, headers={"Accept": "application/json"}),
        "Production health",
    )


def _github_request(
    url: str,
    *,
    read_json: Callable[[urllib.request.Request, str], object] | None = None,
) -> object:
    """Read one absolute GitHub REST URL with the workflow token when available.

    Args:
        url: Absolute URL under the GitHub API base.
        read_json: Injectable loader for the fully constructed HTTP request.

    Returns:
        The decoded GitHub response.

    Raises:
        RecoveryError: The URL is outside the GitHub API base.
    """
    if not url.startswith(f"{GITHUB_API_BASE}/"):
        raise RecoveryError("GitHub API request must target the GitHub API base")
    loader = _read_json if read_json is None else read_json
    headers = {
        "Accept": "application/vnd.github+json",
        "User-Agent": "ComicPile-release-recovery",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    token = os.getenv("GH_TOKEN", "").strip()
    if token:
        headers["Authorization"] = f"Bearer {token}"
    return loader(urllib.request.Request(url, headers=headers), "GitHub API")


def _repository_parts(repository: str) -> tuple[str, str]:
    """Split and URL-quote an ``owner/name`` repository identifier.

    Args:
        repository: ``owner/name`` repository identifier.

    Returns:
        The quoted owner and name.

    Raises:
        RecoveryError: The identifier is not in ``owner/name`` form.
    """
    parts = repository.split("/")
    if len(parts) != 2 or not all(parts):
        raise RecoveryError("repository must use owner/name form")
    return (
        urllib.parse.quote(parts[0], safe=""),
        urllib.parse.quote(parts[1], safe=""),
    )


def _source_from_pull(item: object) -> Source | None:
    """Build a merged main source from a pull payload, or ``None``.

    Args:
        item: One GitHub pull response item.

    Returns:
        The exact source identity when the pull has usable provenance.
    """
    if not isinstance(item, dict):
        return None
    base = item.get("base")
    number = item.get("number")
    merged_at = item.get("merged_at")
    merge_sha = item.get("merge_commit_sha")
    title = item.get("title")
    if not isinstance(base, dict) or base.get("ref") != "main":
        return None
    if (
        not isinstance(number, int)
        or isinstance(number, bool)
        or number < 1
        or not isinstance(merged_at, str)
        or not isinstance(merge_sha, str)
        or SHA_PATTERN.fullmatch(merge_sha) is None
        or not isinstance(title, str)
    ):
        return None
    return Source(number, merged_at, merge_sha, title)


def _fetch_one(
    repository: str,
    number: int,
    request_json: FetchJson = _github_request,
) -> Source:
    """Fetch the exact source identity for one merged pull request.

    Args:
        repository: ``owner/name`` repository identifier.
        number: Pull request number.
        request_json: Injectable JSON loader.

    Returns:
        The merged source identity.

    Raises:
        RecoveryError: The pull is not a merged main PR with valid provenance.
    """
    owner, name = _repository_parts(repository)
    source = _source_from_pull(
        request_json(f"{GITHUB_API_BASE}/repos/{owner}/{name}/pulls/{number}")
    )
    if source is None:
        raise RecoveryError(
            f"PR #{number} is not a merged main PR with valid source provenance"
        )
    return source


def _discover(
    repository: str,
    *,
    since_hours: int,
    request_json: FetchJson = _github_request,
    since: datetime | None = None,
) -> list[Source]:
    """List merged main pull requests inside a bounded recent window.

    Args:
        repository: ``owner/name`` repository identifier.
        since_hours: Lookback in hours, bounded to 1..168. Used only when an
            explicit ``since`` anchor is not supplied.
        request_json: Injectable JSON loader.
        since: Explicit bounded window anchor. When present, it replaces the
            relative lookback cutoff so an older gap stays reachable.

    Returns:
        Merged sources ordered oldest first.

    Raises:
        RecoveryError: The window exceeded its page bound.
    """
    if since_hours < 1 or since_hours > MAX_LOOKBACK_HOURS:
        raise RecoveryError(
            f"recovery lookback must be between 1 and {MAX_LOOKBACK_HOURS} hours"
        )
    if since is not None and since.tzinfo is None:
        raise RecoveryError("recovery anchor must include a timezone")
    cutoff = since if since is not None else datetime.now(UTC) - timedelta(hours=since_hours)
    owner, name = _repository_parts(repository)
    merged: dict[int, Source] = {}
    page_limit = (
        MAX_ANCHOR_DISCOVERY_PAGES if since is not None else MAX_DISCOVERY_PAGES
    )
    for page in range(1, page_limit + 1):
        params = {
            "state": "closed",
            "base": "main",
            "sort": "updated",
            "direction": "desc",
            "per_page": DISCOVERY_PAGE_SIZE,
            "page": page,
        }
        if since is not None:
            # Server-side updated_at filtering keeps the anchored window inside
            # its age bound and avoids paging through unrelated older PRs.
            params["since"] = since.isoformat()
        query = urllib.parse.urlencode(params)
        result = request_json(f"{GITHUB_API_BASE}/repos/{owner}/{name}/pulls?{query}")
        if not isinstance(result, list):
            raise RecoveryError("GitHub pull discovery response must be a list")
        last_updated: datetime | None = None
        for item in result:
            source = _source_from_pull(item)
            if source is not None and _parse_timestamp(source.merged_at) >= cutoff:
                merged[source.number] = source
            if isinstance(item, dict) and isinstance(item.get("updated_at"), str):
                last_updated = _parse_timestamp(str(item["updated_at"]))
        if len(result) < DISCOVERY_PAGE_SIZE or (
            last_updated is not None and last_updated <= cutoff
        ):
            break
    else:
        boundary = "bounded anchor window" if since is not None else "bounded lookback"
        raise RecoveryError(
            f"merged-PR discovery exceeded its {boundary}; no source selected"
        )
    return sorted(
        merged.values(),
        key=lambda source: (_parse_timestamp(source.merged_at), source.number),
    )


def production_revision(payload: object) -> str:
    """Return the native production revision from a healthy identity response.

    Args:
        payload: Decoded ``/api/v2/health`` response.

    Returns:
        The deployed revision SHA.

    Raises:
        RecoveryError: The response is not a healthy native build identity.
    """
    body = _as_object(payload, "production health response")
    if body.get("status") != "ok":
        raise RecoveryError("production health response is not healthy")
    build = _as_object(body.get("build"), "production build identity")
    if build.get("package") != NATIVE_BUILD_PACKAGE:
        raise RecoveryError("production health response lacks the native build identity")
    revision = build.get("revision")
    if not isinstance(revision, str) or SHA_PATTERN.fullmatch(revision) is None:
        raise RecoveryError("production health response lacks a valid deployed revision")
    return revision


class LedgerCursor(Protocol):
    """The ledger cursor surface used by release recovery."""

    def execute(self, query: str, params: object) -> object:
        """Run one query with positional parameters."""
        ...

    def fetchall(self) -> list[tuple[object, ...]]:
        """Return every result row."""
        ...

    def __enter__(self) -> LedgerCursor:
        """Enter this cursor context."""
        ...

    def __exit__(self, *exc: object) -> bool:
        """Close this cursor context."""
        ...


class LedgerConnection(Protocol):
    """The ledger connection surface used by release recovery."""

    def cursor(self) -> LedgerCursor:
        """Open a cursor on this connection."""
        ...

    def __enter__(self) -> LedgerConnection:
        """Enter this connection context."""
        ...

    def __exit__(self, *exc: object) -> bool:
        """Close this connection context."""
        ...


def ledger_connection(dsn: str) -> LedgerConnection:
    """Open a read-only psycopg connection named for pg_stat_activity (#7683)."""
    psycopg = importlib.import_module("psycopg")
    return psycopg.connect(
        dsn,
        connect_timeout=15,
        options="-c default_transaction_read_only=on",
        application_name=LEDGER_CLIENT_APPLICATION_NAME,
    )


def fetch_production_revision(
    health_url: str = PRODUCTION_HEALTH_URL,
    fetch_json: FetchJson = _read_url_json,
) -> str:
    """Read the live production revision from the public health endpoint.

    Args:
        health_url: Production health URL.
        fetch_json: Injectable JSON loader.

    Returns:
        The deployed revision SHA.
    """
    return production_revision(fetch_json(health_url))

"""Public release-coverage helpers that avoid production DB reads."""

from __future__ import annotations

import re
import urllib.parse
from collections.abc import Callable, Sequence

type JsonObject = dict[str, object]
SHA_PATTERN = re.compile(r"^[0-9a-f]{40}$")


def published_release_keys(payload: JsonObject | object) -> set[tuple[int, str]]:
    """Return ``(source_pr_number, source_merge_sha)`` identities from /api/v2/releases."""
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


def missing_sources_from_keys(sources: Sequence[object], published_keys: set[tuple[int, str]]) -> list[object]:
    """Return deployed sources whose exact identity is absent (no DB read)."""
    return [s for s in sources if (s.number, s.merge_commit_sha) not in published_keys]  # type: ignore[attr-defined]


def fetch_public_release_keys(
    base_url: str = "https://comic-pile.vercel.app/api/v2/releases",
    *,
    request_json: Callable[[str], object],
    limit: int = 100,
    max_pages: int = 20,
) -> set[tuple[int, str]]:
    """Collect published source identities from the public releases API (no DB)."""
    keys: set[tuple[int, str]] = set()
    cursor: str | None = None
    for _ in range(max_pages):
        sep = "&" if "?" in base_url else "?"
        url = f"{base_url}{sep}limit={limit}" + (f"&cursor={urllib.parse.quote(cursor)}" if cursor else "")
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
    connect: Callable[[str], object],
    publish_one: Callable[[object, JsonObject], object],
) -> JsonObject:
    """Publish rows through one DB connection; open no connection when rows is empty."""
    if not rows:
        return {"published": 0, "skipped": 0}
    published = 0
    with connect(dsn) as conn:  # type: ignore[union-attr]
        for row in rows:
            publish_one(conn, row)
            published += 1
        commit = getattr(conn, "commit", None)
        if callable(commit):
            commit()
    return {"published": published, "skipped": 0}

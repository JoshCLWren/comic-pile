"""Release-recovery coverage helpers that avoid production DB reads."""

from __future__ import annotations

import urllib.parse
from collections.abc import Callable, Sequence

if __package__:
    from .release_recovery_core import RecoveryError, SHA_PATTERN
else:
    from release_recovery_core import RecoveryError, SHA_PATTERN

type JsonObject = dict[str, object]


def published_release_keys(payload: object) -> set[tuple[int, str]]:
    """Return recorded ``(source_pr_number, source_merge_sha)`` identities.

    The payload is the bounded source-identities window. A malformed payload,
    an entry without both identity fields, or invalid identity values raises
    ``RecoveryError`` instead of looking like "nothing is recorded".
    """
    identities = payload.get("identities") if isinstance(payload, dict) else None
    if not isinstance(identities, list):
        raise RecoveryError("release source identity response must include an identities list")
    keys: set[tuple[int, str]] = set()
    for item in identities:
        if not isinstance(item, dict):
            raise RecoveryError("release source identity entry must be an object")
        if "source_pr_number" not in item or "source_merge_sha" not in item:
            raise RecoveryError(
                "release source identity entry is missing source_pr_number or source_merge_sha"
            )
        number = item["source_pr_number"]
        sha = item["source_merge_sha"]
        if number is None and sha is None:
            continue
        if (
            not isinstance(number, int)
            or isinstance(number, bool)
            or number < 1
            or not isinstance(sha, str)
            or SHA_PATTERN.fullmatch(sha) is None
        ):
            raise RecoveryError("release source identity entry has invalid provenance")
        keys.add((number, sha))
    return keys


def missing_sources_from_keys(sources: Sequence[object], published_keys: set[tuple[int, str]]) -> list[object]:
    """Return deployed sources whose exact identity is absent (no DB read)."""
    return [s for s in sources if (s.number, s.merge_commit_sha) not in published_keys]  # type: ignore[attr-defined]


def fetch_public_release_keys(
    base_url: str = "https://comic-pile.vercel.app/api/v2/releases/source-identities",
    *,
    repository: str,
    since: str,
    request_json: Callable[[str], object],
) -> set[tuple[int, str]]:
    """Collect recorded source identities for a bounded window (no DB)."""
    query = urllib.parse.urlencode({"repository": repository, "since": since})
    separator = "&" if "?" in base_url else "?"
    payload = request_json(f"{base_url}{separator}{query}")
    return published_release_keys(payload)

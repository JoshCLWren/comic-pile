"""Publish release candidates without writing ``releases.provenance_json`` (#7659).

The Rotisserie overlay owns candidate validation and the command line. Its
publisher inserts the legacy JSON column, which #7659 drops, so this module
replaces only the ledger write and runs the overlay's ``main`` around it.
Provenance goes to the typed tables through ``release_provenance_project``.
"""

from __future__ import annotations

import importlib
import json
from contextlib import AbstractContextManager
from typing import Protocol, Self

_SOURCE_ROWS = """
SELECT id, source_pr_number, source_merge_sha
FROM releases
WHERE source_repository = %s
  AND (source_pr_number = %s OR source_merge_sha = %s)
FOR UPDATE
"""

_INSERT_RELEASE = """
INSERT INTO releases (
    source_repository, source_pr_number, source_merge_sha, merged_at,
    released_at, category, title, summary, body, visibility, status,
    sort_order, created_at, updated_at
) VALUES (
    %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, %s, now(), now()
)
ON CONFLICT DO NOTHING
RETURNING id
"""

# The projection casts each value to its column type, so one bad entry would
# abort the whole publish. Keep the entries that fit and report the rest.
_PROJECT_PROVENANCE = """
SELECT public.release_provenance_project(
    %s, COALESCE(jsonb_object_agg(entry.key, entry.value), '{}'::jsonb)
)
FROM jsonb_each(%s::jsonb) AS entry
WHERE public.release_provenance_is_valid(jsonb_build_object(entry.key, entry.value))
"""

_UNFIT_PROVENANCE_KEYS = """
SELECT entry.key
FROM jsonb_each(%s::jsonb) AS entry
WHERE NOT public.release_provenance_is_valid(jsonb_build_object(entry.key, entry.value))
ORDER BY entry.key
"""


class _Cursor(Protocol):
    """The cursor calls this module makes."""

    def execute(self, query: str, params: tuple[object, ...]) -> Self:
        """Execute one parameterized statement."""
        ...

    def fetchall(self) -> list[tuple[object, ...]]:
        """Return every remaining row."""
        ...

    def fetchone(self) -> tuple[object, ...] | None:
        """Return the next row, if any."""
        ...


class _Connection(Protocol):
    """The connection calls this module makes."""

    def transaction(self) -> AbstractContextManager[object]:
        """Open an atomic transaction."""
        ...

    def cursor(self) -> AbstractContextManager[_Cursor]:
        """Open a cursor."""
        ...


class ReleaseIdentityConflictError(ValueError):
    """An existing ledger row belongs to a different PR or merge SHA."""


def _already_present(cursor: _Cursor, payload: dict[str, object]) -> bool:
    """Require a unique, exact, two-key match and never overwrite another source.

    Args:
        cursor: Open ledger cursor.
        payload: Validated release candidate.

    Returns:
        True when this exact source is already in the ledger.

    Raises:
        ReleaseIdentityConflictError: The PR number or merge SHA is bound elsewhere.
    """
    pr_number = payload["source_pr_number"]
    merge_sha = payload["source_merge_sha"]
    rows = cursor.execute(
        _SOURCE_ROWS, (payload["source_repository"], pr_number, merge_sha)
    ).fetchall()
    if not rows:
        return False
    if len(rows) > 1:
        raise ReleaseIdentityConflictError("PR and merge SHA identify different releases")
    if (rows[0][1], rows[0][2]) != (pr_number, merge_sha):
        raise ReleaseIdentityConflictError("source PR or merge SHA is already bound elsewhere")
    return True


def publish_payload(connection: _Connection, payload: dict[str, object]) -> str:
    """Insert at most one release and its typed provenance in one transaction.

    Args:
        connection: Open ledger connection.
        payload: Validated release candidate.

    Returns:
        ``inserted`` or ``already_present``.

    Raises:
        ReleaseIdentityConflictError: The candidate collides with another release.
    """
    with connection.transaction(), connection.cursor() as cursor:
        if _already_present(cursor, payload):
            return "already_present"
        inserted = cursor.execute(
            _INSERT_RELEASE,
            (
                payload["source_repository"],
                payload["source_pr_number"],
                payload["source_merge_sha"],
                payload["merged_at"],
                payload["released_at"],
                payload["category"],
                payload["title"],
                payload["summary"],
                payload.get("body"),
                payload["visibility"],
                payload["status"],
                payload["sort_order"],
            ),
        ).fetchone()
        if inserted is None:
            if _already_present(cursor, payload):
                return "already_present"
            raise ReleaseIdentityConflictError(
                "insert conflicted with an unexpected unique key; no changes committed"
            )
        provenance = json.dumps(payload["provenance_json"])
        cursor.execute(_PROJECT_PROVENANCE, (inserted[0], provenance))
        unfit = [
            str(row[0]) for row in cursor.execute(_UNFIT_PROVENANCE_KEYS, (provenance,)).fetchall()
        ]
        if unfit:
            print(
                f"::warning::release for PR #{payload['source_pr_number']} was published "
                f"without provenance that does not fit the typed shape: {', '.join(unfit)}"
            )
        return "inserted"


def main() -> int:
    """Run the overlay publisher with its ledger write replaced.

    Returns:
        The publisher's exit status.

    Raises:
        RuntimeError: The overlay publisher no longer has the write to replace.
    """
    # The Rotisserie overlay installs the publisher, so import it only here.
    publisher = importlib.import_module("scripts.release_neon_publish")
    if not callable(vars(publisher).get("publish_payload")):
        raise RuntimeError("the overlay publisher has no publish_payload to replace")
    vars(publisher)["publish_payload"] = publish_payload
    return publisher.main()


if __name__ == "__main__":
    raise SystemExit(main())

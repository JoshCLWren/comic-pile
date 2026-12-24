#!/usr/bin/env python3
"""Decide whether a production deploy needs the migration database connector.

Issue #7623: Deploy Production used to fetch the Neon production connection
string and run ``comicpile-migrate plan`` on every deploy, even when no
migration file had changed. Neon only sleeps after five idle minutes, so those
connections kept the production database awake around the clock.

The decision compares the live production revision (the Vercel alias that the
deploy workflow already resolves for alias reconciliation) with the deploy
revision and looks only at ``native/migrate/migrations/``. The GitHub compare
API answers the path question without fetching the live revision into the
shallow deploy checkout.

Every uncertainty fails closed to today's ``plan``/``up`` path: an unknown
live revision, a diverged or truncated comparison, or an API failure never
skips a migration. A skip means no socket is opened: the workflow step that
fetches the connection string is gated on the same decision.
"""

from __future__ import annotations

import argparse
import os
import re
import sys
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

if __package__:
    from .release_recovery_core import (
        GITHUB_API_BASE,
        FetchJson,
        RecoveryError,
        _github_request,
        _repository_parts,
    )
else:  # `python scripts/migration_scope.py` from the repository root
    from release_recovery_core import (
        GITHUB_API_BASE,
        FetchJson,
        RecoveryError,
        _github_request,
        _repository_parts,
    )

MIGRATIONS_PREFIX = "native/migrate/migrations/"
SHA_PATTERN = re.compile(r"[0-9a-f]{40}")
# The compare API returns at most 300 changed files. A full page is treated as
# truncated, because a migration file could be beyond it.
COMPARE_FILE_LIMIT = 300
SKIP_MESSAGE = "no migration files changed since {live}; database not contacted"


@dataclass(frozen=True)
class MigrationScope:
    """Whether this deploy must run the migration plan/apply path.

    Attributes:
        migrate: ``True`` runs the unchanged plan-then-conditional-up path.
        reason: Human-readable decision recorded in the deploy log.
    """

    migrate: bool
    reason: str


def decide_migration_scope(
    *,
    live_revision: str | None,
    deploy_revision: str,
    changed_paths: Sequence[str] | None,
) -> MigrationScope:
    """Decide whether a deploy needs the production migration connector.

    Args:
        live_revision: SHA the production alias serves, or ``None`` when the
            alias could not be verified.
        deploy_revision: SHA this deploy builds and ships.
        changed_paths: Paths changed between the live revision and the deploy
            revision, or ``None`` when the comparison is not conclusive
            (API failure, divergence, truncation).

    Returns:
        A :class:`MigrationScope`. Only a conclusive, migration-free
        comparison returns ``migrate=False``.
    """
    if live_revision is None or SHA_PATTERN.fullmatch(live_revision) is None:
        return MigrationScope(
            True,
            "live production revision unknown; failing closed to the migration plan path",
        )
    if SHA_PATTERN.fullmatch(deploy_revision) is None:
        return MigrationScope(
            True,
            "deploy revision unknown; failing closed to the migration plan path",
        )
    if live_revision == deploy_revision:
        return MigrationScope(False, SKIP_MESSAGE.format(live=live_revision))
    if changed_paths is None:
        return MigrationScope(
            True,
            f"cannot prove nothing changed under {MIGRATIONS_PREFIX} since "
            f"{live_revision}; failing closed to the migration plan path",
        )
    migrations = sorted({path for path in changed_paths if path.startswith(MIGRATIONS_PREFIX)})
    if migrations:
        shown = ", ".join(migrations[:5])
        more = "" if len(migrations) <= 5 else f" (+{len(migrations) - 5} more)"
        return MigrationScope(
            True,
            f"migration files changed since {live_revision}: {shown}{more}",
        )
    return MigrationScope(False, SKIP_MESSAGE.format(live=live_revision))


def changed_paths_between(
    repository: str,
    base_revision: str,
    head_revision: str,
    *,
    request_json: FetchJson | None = None,
) -> list[str] | None:
    """List changed paths between two revisions with the GitHub compare API.

    Args:
        repository: ``owner/name`` repository identifier.
        base_revision: Live production revision.
        head_revision: Deploy revision.
        request_json: Injectable GitHub JSON loader; the default resolves at
            call time so tests and callers can substitute it.

    Returns:
        The changed paths, including the previous path of renamed files, or
        ``None`` when the answer is not conclusive (diverged revisions, a
        truncated file list, or an API failure).
    """
    loader = _github_request if request_json is None else request_json
    owner, name = _repository_parts(repository)
    url = f"{GITHUB_API_BASE}/repos/{owner}/{name}/compare/{base_revision}...{head_revision}"
    try:
        payload = loader(url)
    except RecoveryError:
        return None
    if not isinstance(payload, dict):
        return None
    status = payload.get("status")
    if status == "identical":
        return []
    if status != "ahead":
        # "behind" or "diverged" means the live revision is not an ancestor of
        # the deploy revision, so a path diff cannot bound what ships.
        return None
    files = payload.get("files")
    if not isinstance(files, list) or len(files) >= COMPARE_FILE_LIMIT:
        return None
    paths: list[str] = []
    for item in files:
        if not isinstance(item, dict) or not isinstance(item.get("filename"), str):
            return None
        paths.append(item["filename"])
        # git diff -- <migrations prefix> counts a rename out of the directory
        # as a change; the compare API reports only the destination filename
        # unless previous_filename is also considered.
        previous = item.get("previous_filename")
        if previous is not None:
            if not isinstance(previous, str):
                return None
            paths.append(previous)
    return paths


def _write_output(key: str, value: str) -> None:
    """Write one step output to ``GITHUB_OUTPUT`` when the runner provides it."""
    destination = os.getenv("GITHUB_OUTPUT", "").strip()
    if destination:
        with Path(destination).open("a", encoding="utf-8") as output:
            output.write(f"{key}={value}\n")


def main(argv: list[str] | None = None) -> int:
    """Resolve the scope and emit the ``migrate`` step output."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repository", required=True)
    parser.add_argument("--deploy-sha", required=True)
    parser.add_argument("--live-sha", default="")
    args = parser.parse_args(argv)

    deploy_revision = args.deploy_sha.strip()
    live_revision = args.live_sha.strip() or None
    changed_paths: list[str] | None = None
    if (
        live_revision is not None
        and SHA_PATTERN.fullmatch(live_revision)
        and SHA_PATTERN.fullmatch(deploy_revision)
        and live_revision != deploy_revision
    ):
        changed_paths = changed_paths_between(
            args.repository, live_revision, deploy_revision
        )

    scope = decide_migration_scope(
        live_revision=live_revision,
        deploy_revision=deploy_revision,
        changed_paths=changed_paths,
    )
    print(scope.reason)
    _write_output("migrate", "true" if scope.migrate else "false")
    return 0


if __name__ == "__main__":
    sys.exit(main())

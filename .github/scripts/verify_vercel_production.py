#!/usr/bin/env python3
"""Deploy-production entrypoint for the shared deployed-revision verdict.

This script name and CLI contract are stable for ``deploy-production.yml``:
print the verified production-alias SHA and exit 0 only when the alias
verifies, otherwise print nothing to stdout and exit 1. The decision itself
is owned by ``scripts/deployed_revision.py`` (alias API = deployment truth);
this module only adapts its environment configuration to that shared
function and preserves the historical helper names.
"""

from __future__ import annotations

import importlib
import os
import re
import sys
from pathlib import Path

# Running ``python3 .github/scripts/verify_vercel_production.py`` puts this
# directory (not the repository root) on sys.path; add the root so the shared
# scripts package resolves, then bind its names without a non-top import.
_REPO_ROOT = str(Path(__file__).resolve().parents[2])
if _REPO_ROOT not in sys.path:
    sys.path.insert(0, _REPO_ROOT)

_deployed = importlib.import_module("scripts.deployed_revision")
EXPECTED_ORG = _deployed.EXPECTED_ORG
EXPECTED_REPO = _deployed.EXPECTED_REPO
EXPECTED_VERCEL_ORG = _deployed.EXPECTED_VERCEL_ORG
EXPECTED_VERCEL_REPO = _deployed.EXPECTED_VERCEL_REPO
PRODUCTION_ALIAS = _deployed.PRODUCTION_ALIAS
DeployedRevisionVerdict = _deployed.DeployedRevisionVerdict
fetch_alias_revision = _deployed.fetch_alias_revision
fetch_deployed_revision_verdict = _deployed.fetch_deployed_revision_verdict
verified_alias_sha = _deployed.verified_alias_sha

SHA_PATTERN = re.compile(r"[0-9a-f]{40}")

__all__ = [
    "EXPECTED_ORG",
    "EXPECTED_REPO",
    "EXPECTED_VERCEL_ORG",
    "EXPECTED_VERCEL_REPO",
    "PRODUCTION_ALIAS",
    "SHA_PATTERN",
    "DeployedRevisionVerdict",
    "fetch_deployed_revision_verdict",
    "fetch_production_sha",
    "main",
    "verified_sha",
]


def verified_sha(payload: object, project_id: str) -> str | None:
    """Return the SHA only when Vercel confirms the exact live production target."""
    return verified_alias_sha(payload, project_id)


def fetch_production_sha(*, token: str, team_id: str, project_id: str) -> str | None:
    """Inspect the actual production hostname, not the most recent READY row."""
    return fetch_alias_revision(token=token, team_id=team_id, project_id=project_id)


def main() -> int:
    """Emit the alias SHA only when the shared verdict confirms deployment.

    Content (health) lag does not fail this deploy-verification entrypoint:
    ``deployed`` follows alias truth, and the deploy workflow's later health
    smoke confirms content convergence. Recovery publication additionally
    requires publishable content containment in the same shared verdict.
    """
    verdict = fetch_deployed_revision_verdict(
        None,
        vercel_token=os.environ.get("VERCEL_TOKEN", ""),
        vercel_team_id=os.environ.get("VERCEL_ORG_ID", ""),
        vercel_project_id=os.environ.get("VERCEL_PROJECT_ID", ""),
    )
    if not verdict.deployed or verdict.alias_revision is None:
        detail = verdict.alias_error or "alias did not verify as READY production"
        print(f"Vercel alias verification unavailable: {detail}", file=sys.stderr)
        return 1
    if verdict.content_error is not None:
        print(
            f"Vercel alias verified; content revision unavailable: {verdict.content_error}",
            file=sys.stderr,
        )
    print(verdict.alias_revision)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

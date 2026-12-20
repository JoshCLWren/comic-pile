#!/usr/bin/env python3
"""Let a merge-time release writer run wait for the deploy instead of failing.

Issue #7436: the Release writer starts when a pull request merges. Production
usually has not deployed that merge yet, so the old strict check failed the
run on normal deploy lag. Deploy-driven recovery then published the note
later, but every merge left a red run behind.

``decide`` reads the shared deployed-revision verdict for the merge:

* ``publish`` -- alias and content both contain the merge. Persist now.
* ``wait`` -- both readers answered, and at least one does not contain the
  merge yet. This is normal deploy lag. The run ends green and publishes
  nothing. The next Deploy Production run starts recovery, which publishes
  the note (and a scheduled sweep covers a missed deploy event).
* error -- a reader failed or returned no revision. The run still fails,
  because missing evidence is not deploy lag.

The #4810 gate is unchanged: nothing is persisted or announced unless the
verdict is ``publishable`` for the merge.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

if __package__:
    from .deployed_revision import (
        DeployedRevisionVerdict,
        FetchVerdict,
        fetch_deployed_revision_verdict,
        require_verdict_evidence,
    )
    from .release_recovery import git_is_ancestor
    from .release_recovery_core import (
        PRODUCTION_HEALTH_URL,
        SHA_PATTERN,
        FetchJson,
        RecoveryError,
        _fetch_one,
        _github_request,
    )
else:  # `python scripts/release_deploy_wait.py` from the repository root
    from deployed_revision import (
        DeployedRevisionVerdict,
        FetchVerdict,
        fetch_deployed_revision_verdict,
        require_verdict_evidence,
    )
    from release_recovery import git_is_ancestor
    from release_recovery_core import (
        PRODUCTION_HEALTH_URL,
        SHA_PATTERN,
        FetchJson,
        RecoveryError,
        _fetch_one,
        _github_request,
    )

PUBLISH = "publish"
WAIT = "wait"


def decide(verdict: DeployedRevisionVerdict) -> str:
    """Classify one verdict for a merge-time persist.

    Args:
        verdict: Shared deployed-revision verdict for the merge commit.

    Returns:
        ``publish`` when production contains the merge, else ``wait``.

    Raises:
        RecoveryError: A reader failed or returned no revision.
    """
    require_verdict_evidence(verdict)
    if verdict.publishable:
        return PUBLISH
    return WAIT


def decide_for_pr(
    repository: str,
    pr_number: int,
    *,
    request_json: FetchJson = _github_request,
    fetch_verdict: FetchVerdict | None = None,
    health_url: str = PRODUCTION_HEALTH_URL,
) -> dict[str, str]:
    """Load the merge SHA and verdict for one merged PR and classify it.

    Args:
        repository: ``owner/name`` repository identifier.
        pr_number: Merged pull request number.
        request_json: Injectable GitHub JSON loader.
        fetch_verdict: Injectable verdict loader (tests use a fake).
        health_url: Production health URL for the default loader.

    Returns:
        ``decision``, ``deployed`` (``true``/``false``) and ``merge_sha``.

    Raises:
        RecoveryError: Bad input, bad provenance, or missing evidence.
    """
    if pr_number < 1:
        raise RecoveryError("--pr must be positive")
    merge_sha = _fetch_one(repository, pr_number, request_json).merge_commit_sha
    if SHA_PATTERN.fullmatch(merge_sha) is None:
        raise RecoveryError("a valid merge SHA is required")
    if fetch_verdict is None:
        verdict = fetch_deployed_revision_verdict(
            merge_sha, health_url=health_url, is_ancestor=git_is_ancestor
        )
    else:
        verdict = fetch_verdict(merge_sha)
    decision = decide(verdict)
    return {
        "decision": decision,
        "deployed": "true" if decision == PUBLISH else "false",
        "merge_sha": merge_sha,
        "alias_revision": verdict.alias_revision or "",
        "content_revision": verdict.content_revision or "",
    }


def wait_summary(pr_number: int, result: dict[str, str]) -> str:
    """Render the step summary for a run that waits for the deploy.

    Args:
        pr_number: Merged pull request number.
        result: Output of :func:`decide_for_pr`.

    Returns:
        Markdown for ``GITHUB_STEP_SUMMARY``.
    """
    return (
        f"### Release note for PR #{pr_number} waits for the deploy\n\n"
        f"- Merge SHA: `{result['merge_sha']}`\n"
        f"- Production alias revision: `{result['alias_revision']}`\n"
        f"- Production content revision: `{result['content_revision']}`\n"
        "- Production does not contain this merge yet. Nothing was published.\n"
        "- Recovery publishes this note after the next successful Deploy Production run.\n"
        "- A scheduled recovery sweep also runs, in case a deploy event is missed.\n"
    )


def _append(env_name: str, text: str) -> None:
    destination = os.getenv(env_name, "").strip()
    if destination:
        with Path(destination).open("a", encoding="utf-8") as handle:
            handle.write(text)


def main(argv: list[str] | None = None) -> int:
    """Run the merge-time deploy decision for one merged pull request."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repository", required=True)
    parser.add_argument("--pr", required=True, type=int)
    parser.add_argument("--health-url", default=PRODUCTION_HEALTH_URL)
    args = parser.parse_args(argv)
    try:
        result = decide_for_pr(args.repository, args.pr, health_url=args.health_url)
    except RecoveryError as exc:
        print(f"release deploy wait failed: {exc}", file=sys.stderr)
        return 1
    _append("GITHUB_OUTPUT", f"deployed={result['deployed']}\n")
    if result["decision"] == WAIT:
        _append("GITHUB_STEP_SUMMARY", wait_summary(args.pr, result))
        print(
            f"::notice::PR #{args.pr} is not in production yet; "
            "deploy recovery publishes its release note"
        )
    print(json.dumps(result, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

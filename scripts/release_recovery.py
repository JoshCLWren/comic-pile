# ruff: noqa: E402, F401, F403, F405, F811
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

"""




from __future__ import annotations

import argparse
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
from scripts.release_recovery_select import (
    _lookup_existing_rows,
    select_missing_source,
    select_sources,
)  # noqa: F401
from scripts.release_recovery_coverage import (
    _lookup_coverage_rows,
    verify_coverage,
)  # noqa: F401
from scripts.release_recovery_ground import (
    _changed_files,
    _load_candidate,
    _write_coverage_markdown,
    _write_outputs,
    ground_candidate,
    is_test_file,
)  # noqa: F401

def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)

    select_parser = subparsers.add_parser("select")
    select_parser.add_argument("--repository", required=True)
    select_parser.add_argument("--pr", type=int)
    select_parser.add_argument(
        "--lookback-hours", type=int, default=DEFAULT_LOOKBACK_HOURS
    )
    select_parser.add_argument("--since")
    select_parser.add_argument("--health-url", default=PRODUCTION_HEALTH_URL)

    coverage_parser = subparsers.add_parser("verify-coverage")
    coverage_parser.add_argument("--repository", required=True)
    coverage_parser.add_argument(
        "--lookback-hours", type=int, default=DEFAULT_LOOKBACK_HOURS
    )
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
            anchor = (
                parse_anchor(args.since)
                if getattr(args, "since", None)
                else None
            )
            def revision() -> str:
                """Read the live production revision for this bounded run."""
                return fetch_production_revision(args.health_url)

            if args.command == "select":
                summary = select_sources(
                    args.repository,
                    since_hours=args.lookback_hours,
                    pr_number=args.pr,
                    since=anchor,
                    fetch_revision=revision,
                )
            else:
                summary = verify_coverage(
                    args.repository,
                    since_hours=args.lookback_hours,
                    since=anchor,
                    fetch_revision=revision,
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

# ruff: noqa: E402, F401, F403, F405
"""Release recovery helper module."""
from __future__ import annotations

import sys
from pathlib import Path
_ROOT = Path(__file__).resolve().parents[1]
if str(_ROOT) not in sys.path:
    sys.path.insert(0, str(_ROOT))

import argparse
import copy
import importlib
import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from datetime import UTC, datetime, timedelta
from pathlib import Path

PRODUCTION_HEALTH_URL = "https://comic-pile.vercel.app/api/v2/health"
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



__all__ = [name for name in globals() if not name.startswith("__")]

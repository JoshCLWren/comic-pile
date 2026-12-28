#!/usr/bin/env python3
"""Duration-aware Rust test shard assignment for CI.

Hash-partitioning tests by name (the previous ``--partition hash:`` scheme)
made shard walls diverge when durations vary: in CI run 49507344285 the
three shards ran 573/580/584 tests whose recorded durations summed to
2151s/3219s/2536s (nextest walls 270s/404s/321s), driven by a handful of
120-263s migration tests landing unevenly.

This script assigns tests with the deterministic longest-processing-time
(LPT) greedy rule over the checked-in baseline
(``scripts/rust_test_durations.json``): names are considered slowest first
(ties broken by name) and each is placed on the lightest shard (ties broken
by shard index). Discovery is the ``cargo nextest list`` output produced in
CI at runtime, so the discovered set is the source of truth: every listed
test lands in exactly one shard, names missing from the baseline (new
tests) get the median recorded duration, and stale baseline entries for
deleted tests are ignored.

The assignment unit is the test *name*, not the (binary, name) pair,
because shards run via ``nextest run -- <names> --exact``, which selects a
name in every binary that defines it. Grouping by name keeps those copies
together in one shard (today exactly one name,
``every_operation_requires_authentication``, exists in four binaries).

Regenerating the baseline: after a successful main CI run, download the
six ``Rust tests (shard N/6)`` job logs:
``gh run view --job <job-id> --log > shard-N.log`` (per shard), list the
tests at that run's commit:
``cargo nextest list --workspace --locked --all-targets
--message-format json > list.json``, then run
``python3 scripts/rust_test_shards.py --update-baseline
--source "CI run <run-id> (<sha>)" --logs shard-1.log shard-2.log
shard-3.log shard-4.log shard-5.log shard-6.log --list-json list.json``.
Update mode is fail-closed: empty logs and any missing/extra names versus
the list output are fatal (counts in the error), and the baseline is only
replaced via a same-directory temp file + rename after validation passes.
Commit the refreshed baseline with the change that observed the drift.

Usage (assignment mode, one test name per line on stdout, summary on
stderr): ``python3 scripts/rust_test_shards.py --list-json <file>
--shard 1 --shard-count 6``.

Planning mode (``--plan-shards``) chooses the shard count itself: the
smallest supported count whose predicted wall (baseline durations over
``--test-threads`` concurrent runners) fits the shard job timeout minus
its non-test overhead. A raw test-count threshold cannot do this: CI run
52149519305 picked 207 tests (195 names) of which only 62 names had
measured durations, and the one shard the old ``< 600 tests`` rule chose
ran 1354s of tests plus job overhead and was cancelled at its 25-minute
timeout. Unmeasured
tests are weighted pessimistically (see ``UNMEASURED_WEIGHT_MS``):
unmeasured is exactly the class that timed out, and predicting it at the
measured median would re-choose one shard and time out again.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import statistics
import sys
from collections.abc import Iterable, Mapping, Sequence
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
BASELINE_RELATIVE_PATH = Path("scripts") / "rust_test_durations.json"
MIN_MEASURED_FRACTION = 0.9

# Supported shard counts, smallest first: planning picks the first whose
# predicted wall fits the job budget. The workflow builds its matrix as
# ``seq 1 <count>``, so any positive count works; six is today's maximum
# runner spend (see rust-roll.yml).
PLAN_SHARD_COUNTS = (1, 2, 3, 6)

# Per-shard time around the test wall itself, reserved out of the shard
# job timeout before budgeting tests: checkout and toolchain setup, the
# multi-GB archive download and extraction, Postgres service startup, and
# shard 1's missing-database-URL guard. Measured ≈150s in run
# 52149519305; reserved generously so a predicted fit still lands inside
# the real timeout.
JOB_OVERHEAD_RESERVE_SECONDS = 480

# Weight (ms) for a test the baseline has never measured. Unmeasured is
# the risk class that timed the single shard out: run 52149519305 picked
# 90 tests over 60s of which 75 were unmeasured, while the median
# measured duration is 0.8s. Planning unmeasured tests at the median
# would re-choose one shard and time out again, so plan them as slow
# until a main run measures them. 60s was still too optimistic: the
# same workload's 2-shard plan timed out at 25 minutes (run 52204209675)
# because unknown DB migration tests actually ran 150-250s and
# contended on the shared Postgres service, so 120s is the conservative
# floor.
UNMEASURED_WEIGHT_MS = 120_000

ANSI_RE = re.compile(r"(?:\x1b|\^\[)\[[0-9;]*m")
LOG_LINE_RE = re.compile(
    r"\b(?:PASS|FAIL)\s*\[\s*([0-9]+(?:\.[0-9]+)?)s\]\s*"
    r"\(\s*\d+/\d+\)\s+(\S+)\s+(\S+)"
)


def load_baseline(path: Path) -> dict[str, int]:
    """Load and validate the checked-in duration baseline JSON (ms by name)."""
    parsed = json.loads(path.read_text(encoding="utf-8"))
    durations = parsed.get("durations_ms") if isinstance(parsed, dict) else None
    if not isinstance(durations, dict):
        raise ValueError(f"{path}: missing durations_ms object")
    if not durations:
        raise ValueError(f"{path}: durations_ms is empty; regenerate with --update-baseline")
    validated: dict[str, int] = {}
    for name, value in durations.items():
        if not isinstance(name, str) or not isinstance(value, (int, float)) or value <= 0:
            raise ValueError(f"{path}: duration for {name!r} must be a positive number")
        validated[name] = int(value)
    return validated


def parse_list_output(text: str) -> list[tuple[str, str]]:
    """Parse ``cargo nextest list --message-format json`` output.

    Returns sorted unique (binary-id, test-name) pairs for tests the
    default run would execute (not ignored, filter-match "matches").
    Build noise before the JSON object is tolerated.
    """
    start = text.find("{")
    if start < 0:
        raise ValueError("no JSON object found in nextest list output")
    root, _ = json.JSONDecoder().raw_decode(text[start:])
    suites = root.get("rust-suites") if isinstance(root, dict) else None
    if not isinstance(suites, dict):
        raise ValueError("nextest list output has no rust-suites object")
    pairs: set[tuple[str, str]] = set()
    for binary_id, suite in suites.items():
        if not isinstance(suite, dict):
            continue
        testcases = suite.get("testcases")
        if not isinstance(testcases, dict):
            continue
        for name, meta in testcases.items():
            if isinstance(meta, dict):
                if meta.get("ignored"):
                    continue
                status = (meta.get("filter-match") or {}).get("status")
                if status is not None and status != "matches":
                    continue
            pairs.add((str(binary_id), str(name)))
    return sorted(pairs)


def fallback_weight(weights: Mapping[str, int]) -> int:
    """Median measured duration, at least 1ms, for tests missing baselines."""
    if not weights:
        return 1
    return max(1, int(statistics.median(weights.values())))


def assign_shards(
    pairs: Sequence[tuple[str, str]],
    durations_ms: Mapping[str, int],
    shard_count: int,
    *,
    unmeasured_weight_ms: int | None = None,
) -> tuple[list[list[str]], list[int], dict[str, int]]:
    """Assign discovered (binary, name) pairs to shards by name via LPT.

    Names duplicated across binaries form one unit (see module docstring).
    Returns per-shard sorted name lists, summed durations, and the
    effective per-name weights used (baseline or median fallback). A
    non-None ``unmeasured_weight_ms`` raises the fallback floor to that
    weight so planning never assumes an unmeasured test is fast.
    """
    if not isinstance(shard_count, int) or shard_count < 1:
        raise ValueError(f"shard count must be a positive integer, got {shard_count!r}")
    names = sorted({name for _, name in pairs})
    known = {name: durations_ms[name] for name in names if name in durations_ms}
    fallback = fallback_weight(known)
    if unmeasured_weight_ms is not None:
        fallback = max(fallback, unmeasured_weight_ms)
    weights = {name: durations_ms.get(name, fallback) for name in names}
    ordered = sorted(names, key=lambda name: (-weights[name], name))
    shards: list[list[str]] = [[] for _ in range(shard_count)]
    sums = [0] * shard_count
    for name in ordered:
        lightest = min(range(shard_count), key=lambda i: (sums[i], i))
        shards[lightest].append(name)
        sums[lightest] += weights[name]
    for shard in shards:
        shard.sort()
    return shards, sums, weights


def plan_shard_count(
    names: Sequence[str],
    durations_ms: Mapping[str, int],
    *,
    job_timeout_s: int,
    test_threads: int,
) -> int:
    """Smallest supported shard count whose predicted wall fits the job.

    ``--test-threads N`` runs N tests concurrently inside a shard, so the
    predicted wall of a shard is its serialized duration sum divided by
    N. The budget is the shard job's timeout minus its non-test overhead
    (``JOB_OVERHEAD_RESERVE_SECONDS``). Unmeasured names are weighted
    pessimistically so a pick of few but slow database tests is split
    instead of timing out one shard.
    """
    if not names:
        return 1
    wall_budget_ms = max(0, job_timeout_s - JOB_OVERHEAD_RESERVE_SECONDS) * 1000
    pairs = [("bin", name) for name in names]
    for count in PLAN_SHARD_COUNTS:
        _shards, sums, _weights = assign_shards(
            pairs, durations_ms, count, unmeasured_weight_ms=UNMEASURED_WEIGHT_MS
        )
        if max(sums) <= wall_budget_ms * test_threads:
            return count
    return PLAN_SHARD_COUNTS[-1]


def assert_measured_coverage(
    names: Sequence[str],
    durations_ms: Mapping[str, int],
    min_fraction: float = MIN_MEASURED_FRACTION,
) -> int:
    """Require >= min_fraction of names to carry a measured duration.

    Guards against an empty or near-empty baseline silently degrading to
    count-equal fallback weights. Raises naming measured/discovered counts.
    """
    known = sum(1 for name in names if name in durations_ms)
    required = math.ceil(len(names) * min_fraction) if names else 1
    if not names or known < required:
        raise ValueError(
            f"only {known}/{len(names)} discovered tests have measured durations "
            f"(minimum {required} at {min_fraction} coverage); "
            "regenerate the baseline with --update-baseline"
        )
    return known


def parse_nextest_log(text: str) -> dict[tuple[str, str], int]:
    """Parse per-test durations (ms) from nextest default-reporter CI logs.

    Accepts raw logs (ANSI escapes) and ``gh run view --log`` output
    (literal ``^[`` sequences and timestamp/job prefixes). Repeated lines
    for one test within a single log are retries: the slowest attempt wins.
    """
    durations: dict[tuple[str, str], int] = {}
    for line in text.splitlines():
        match = LOG_LINE_RE.search(ANSI_RE.sub("", line))
        if not match:
            continue
        milliseconds = round(float(match.group(1)) * 1000)
        key = (match.group(2), match.group(3))
        durations[key] = max(milliseconds, durations.get(key, 0))
    return durations


def aggregate_by_name(parsed: Mapping[tuple[str, str], int]) -> dict[str, int]:
    """Sum (binary, name) durations into per-name weights."""
    aggregated: dict[str, int] = {}
    for (_, name), milliseconds in parsed.items():
        aggregated[name] = aggregated.get(name, 0) + milliseconds
    return aggregated


def assert_log_names_match_discovery(
    durations_by_name: Mapping[str, int],
    discovered_names: Iterable[str],
) -> None:
    """Require log-derived names to exactly match the discovered name set.

    Zero durations and any missing/extra names are fatal, with counts in
    the error, so an unrelated or partial log can never replace a good
    baseline. Writes nothing itself.
    """
    logged = set(durations_by_name)
    if not logged:
        raise ValueError(
            "no parseable per-file durations in the supplied logs "
            "(zero durations); baseline not written"
        )
    discovered = set(discovered_names)
    missing = sorted(discovered - logged)
    extra = sorted(logged - discovered)
    if missing or extra:
        raise ValueError(
            "log test set does not match discovered tests: "
            f"missing={len(missing)} extra={len(extra)} "
            f"(first missing: {missing[0] if missing else 'none'}; "
            f"first extra: {extra[0] if extra else 'none'}); baseline not written"
        )


def write_json_atomic(path: Path, payload: Mapping[str, object]) -> None:
    """Write JSON via a same-directory temp file + rename (never truncate)."""
    temp_path = path.with_name(f"{path.name}.tmp-{os.getpid()}")
    try:
        temp_path.write_text(
            f"{json.dumps(payload, indent=2, sort_keys=False)}\n", encoding="utf-8"
        )
        temp_path.replace(path)
    except BaseException:
        temp_path.unlink(missing_ok=True)
        raise


def _update_baseline(args: argparse.Namespace, baseline_path: Path) -> None:
    if not args.logs:
        raise ValueError("--update-baseline requires --logs <file...>")
    if not args.list_json:
        raise ValueError("--update-baseline requires --list-json <nextest list output>")
    parsed: dict[tuple[str, str], int] = {}
    for log_path in args.logs:
        for key, milliseconds in parse_nextest_log(
            Path(log_path).read_text(encoding="utf-8", errors="ignore")
        ).items():
            if key in parsed:
                raise ValueError(f"test {key[0]}::{key[1]} appears in multiple shard logs")
            parsed[key] = milliseconds
    by_name = aggregate_by_name(parsed)
    # Validate before touching the existing baseline: empty or mismatched
    # logs fail here and leave the checked-in file byte-identical.
    discovered_names = {
        name for _, name in parse_list_output(Path(args.list_json).read_text(encoding="utf-8"))
    }
    assert_log_names_match_discovery(by_name, discovered_names)
    payload: dict[str, object] = {
        "source": args.source
        or "recorded nextest durations (see header of scripts/rust_test_shards.py)",
        "unit": "milliseconds per test name (nextest default-reporter duration, "
        "summed across binaries defining the same name)",
        "durations_ms": dict(sorted(by_name.items())),
    }
    write_json_atomic(baseline_path, payload)
    print(f"wrote {len(by_name)} durations to {baseline_path}")


def _selected_pairs(
    only_file: str | None, pairs: list[tuple[str, str]]
) -> list[tuple[str, str]]:
    """Restrict discovery to the picked names (#8022), failing closed.

    A name the picker selected but discovery lacks is a hard error, never
    a silent drop; with no ``--only-file`` the full discovered set is the
    selection. An empty selection is an error in every mode.
    """
    if not only_file:
        return pairs
    selected = {
        line.strip()
        for line in Path(only_file).read_text(encoding="utf-8").splitlines()
        if line.strip()
    }
    discovered = {name for _, name in pairs}
    if not selected or not selected <= discovered:
        raise ValueError(
            f"picker selection of {len(selected)} names is empty or "
            f"outside the {len(discovered)} discovered tests"
        )
    return [(binary, name) for binary, name in pairs if name in selected]


def _plan_shards(args: argparse.Namespace, baseline_path: Path) -> None:
    """Print the planned shard count on stdout, evidence on stderr."""
    if not args.list_json:
        raise ValueError("--list-json <nextest list output> is required")
    if not args.only_file:
        raise ValueError("--plan-shards requires --only-file with the picked test names")
    if args.job_timeout_seconds <= 0:
        raise ValueError(f"--job-timeout-seconds must be positive, got {args.job_timeout_seconds!r}")
    if args.test_threads < 1:
        raise ValueError(f"--test-threads must be a positive integer, got {args.test_threads!r}")
    pairs = parse_list_output(Path(args.list_json).read_text(encoding="utf-8"))
    if not pairs:
        raise ValueError("no tests discovered in nextest list output")
    selected_pairs = _selected_pairs(args.only_file, pairs)
    durations = load_baseline(baseline_path)
    names = sorted({name for _, name in selected_pairs})
    count = plan_shard_count(
        names,
        durations,
        job_timeout_s=args.job_timeout_seconds,
        test_threads=args.test_threads,
    )
    print(
        f"planned {count} shard(s) for {len(names)} picked tests "
        f"(job timeout {args.job_timeout_seconds}s, {args.test_threads} test threads, "
        f"unmeasured weight {UNMEASURED_WEIGHT_MS}ms)",
        file=sys.stderr,
    )
    print(count)


def _print_shard(args: argparse.Namespace, baseline_path: Path) -> None:
    if not args.list_json:
        raise ValueError("--list-json <nextest list output> is required")
    if not isinstance(args.shard, int) or not (1 <= args.shard <= args.shard_count):
        raise ValueError(f"--shard must be between 1 and --shard-count ({args.shard_count})")
    pairs = parse_list_output(Path(args.list_json).read_text(encoding="utf-8"))
    if not pairs:
        raise ValueError("no tests discovered in nextest list output")
    # Picker selection (#8022): assign only the selected names; an empty
    # shard is fine for a small selection.
    pairs = _selected_pairs(args.only_file, pairs)
    durations = load_baseline(baseline_path)
    shards, sums, _weights = assign_shards(pairs, durations, args.shard_count)
    mine = shards[args.shard - 1]
    if not mine and not args.only_file:
        raise ValueError(f"shard {args.shard}/{args.shard_count} would be empty")
    names = {name for _, name in pairs}
    unknown = sum(1 for name in names if name not in durations)
    print(
        f"rust-test-shard {args.shard}/{args.shard_count}: tests={len(mine)} "
        f"predicted_ms={sums[args.shard - 1]} all_sums_ms={'/'.join(map(str, sums))} "
        f"discovered_pairs={len(pairs)} discovered_names={len(names)} "
        f"unknown_durations={unknown}",
        file=sys.stderr,
    )
    if mine:
        print("\n".join(mine))


def main(argv: Sequence[str] | None = None) -> int:
    """Run shard assignment or fail-closed baseline regeneration."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--shard", type=int)
    parser.add_argument("--shard-count", type=int, default=6)
    parser.add_argument("--baseline")
    parser.add_argument("--list-json")
    parser.add_argument("--only-file",
                        help="assign only test names listed in this file")
    parser.add_argument("--logs", nargs="*", default=[])
    parser.add_argument("--source")
    parser.add_argument("--update-baseline", action="store_true")
    parser.add_argument(
        "--plan-shards", action="store_true",
        help="print the smallest shard count whose predicted wall fits the job timeout",
    )
    parser.add_argument(
        "--job-timeout-seconds", type=int, default=1500,
        help="shard job timeout to plan against (rust-test timeout-minutes * 60)",
    )
    parser.add_argument(
        "--test-threads", type=int, default=8,
        help="concurrent tests per shard (nextest --test-threads)",
    )
    args = parser.parse_args(argv)
    baseline_path = (REPO_ROOT / args.baseline) if args.baseline else (
        REPO_ROOT / BASELINE_RELATIVE_PATH
    )
    if args.update_baseline:
        _update_baseline(args, baseline_path)
    elif args.plan_shards:
        _plan_shards(args, baseline_path)
    else:
        _print_shard(args, baseline_path)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError) as error:
        print(f"rust_test_shards: {error}", file=sys.stderr)
        sys.exit(1)

"""Tests for the duration-aware Rust test shard assignment."""

from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rust_test_shards import (
    aggregate_by_name,
    assign_shards,
    assert_log_names_match_discovery,
    assert_measured_coverage,
    load_baseline,
    parse_list_output,
    parse_nextest_log,
)

REPO_ROOT = Path(__file__).resolve().parents[1]
SCRIPT = REPO_ROOT / "scripts" / "rust_test_shards.py"
BASELINE = REPO_ROOT / "scripts" / "rust_test_durations.json"

BALANCE_TOLERANCE = 0.05


def _list_output(pairs: list[tuple[str, str]]) -> str:
    suites: dict[str, dict[str, object]] = {}
    for binary, name in pairs:
        suite = suites.setdefault(binary, {"testcases": {}})
        testcases = suite["testcases"]
        assert isinstance(testcases, dict)
        testcases[name] = {"ignored": False, "filter-match": {"status": "matches"}}
    payload = {"rust-suites": suites, "test-count": len(pairs)}
    return f"build noise line\n{json.dumps(payload)}\n"


class AssignmentTests(unittest.TestCase):
    """LPT assignment, grouping, fallback, and coverage-guard behavior."""

    def test_slowest_tests_land_on_different_shards(self) -> None:
        """The two slowest tests never share a shard."""
        durations = {"a": 1000, "b": 900, "c": 100, "d": 100, "e": 100, "f": 100}
        pairs = [("bin", name) for name in durations]
        shards, _sums, _weights = assign_shards(pairs, durations, 3)
        shard_of = {name: i for i, shard in enumerate(shards) for name in shard}
        self.assertNotEqual(shard_of["a"], shard_of["b"])

    def test_deterministic_regardless_of_listing_order(self) -> None:
        """Reversing discovery order changes nothing."""
        durations = {"a": 5, "b": 5, "c": 5, "d": 7}
        pairs = [("bin", name) for name in durations]
        forward = assign_shards(pairs, durations, 2)
        reversed_pairs = assign_shards(list(reversed(pairs)), durations, 2)
        self.assertEqual(forward, reversed_pairs)
        self.assertEqual(assign_shards(pairs, durations, 2), forward)

    def test_unknown_tests_get_median_fallback_and_exactly_one_shard(self) -> None:
        """Unknown names use the median weight and appear once."""
        pairs = [("bin1", "known"), ("bin2", "brand_new"), ("bin1", "known")]
        _shards, _sums, weights = assign_shards(pairs, {"known": 42}, 2)
        self.assertEqual(weights["brand_new"], 42)
        shards, _s, _w = assign_shards(pairs, {"known": 42}, 3)
        flattened = [name for shard in shards for name in shard]
        self.assertEqual(sorted(flattened), ["brand_new", "known"])

    def test_same_name_in_multiple_binaries_stays_in_one_shard(self) -> None:
        """A name defined by several binaries is one unit."""
        durations = {"dup": 1000, "x": 900, "y": 100, "z": 100}
        pairs = [("b1", "dup"), ("b2", "dup"), ("b1", "x"), ("b1", "y"), ("b1", "z")]
        shards, _sums, _weights = assign_shards(pairs, durations, 3)
        flattened = [name for shard in shards for name in shard]
        self.assertEqual(flattened.count("dup"), 1)
        self.assertEqual(sorted(flattened), ["dup", "x", "y", "z"])

    def test_coverage_guard_rejects_empty_and_near_empty(self) -> None:
        """Empty and half-covered baselines fail the guard."""
        names = [f"t{i}" for i in range(100)]
        with self.assertRaisesRegex(ValueError, r"only 0/100"):
            assert_measured_coverage(names, {})
        half = dict.fromkeys(names[:50], 1)
        with self.assertRaisesRegex(ValueError, r"minimum 90 at 0.9 coverage"):
            assert_measured_coverage(names, half)
        self.assertEqual(assert_measured_coverage(names, dict.fromkeys(names, 1)), 100)


class ParsingTests(unittest.TestCase):
    """nextest list/log parsing and baseline loading."""

    def test_list_output_skips_ignored_and_non_matching(self) -> None:
        """Ignored and filtered-out tests are not discovered."""
        payload = {
            "rust-suites": {
                "bin": {
                    "testcases": {
                        "runs": {"ignored": False, "filter-match": {"status": "matches"}},
                        "ignored_test": {"ignored": True},
                        "filtered_out": {
                            "ignored": False,
                            "filter-match": {"status": "skipped"},
                        },
                    }
                }
            }
        }
        pairs = parse_list_output(f"noise\n{json.dumps(payload)}")
        self.assertEqual(pairs, [("bin", "runs")])

    def test_log_parsing_handles_ansi_and_retries(self) -> None:
        """ANSI is stripped and retries keep the slowest attempt."""
        text = (
            "job\t\x1b[32m PASS [   1.500s] (1/3) pkg::bin slow_test\n"
            "job\t FAIL [   0.250s] (2/3) pkg::bin flaky_test\n"
            "job\t PASS [   2.000s] (3/3) pkg::bin flaky_test\n"
            "not a test line\n"
        )
        parsed = parse_nextest_log(text)
        self.assertEqual(parsed[("pkg::bin", "slow_test")], 1500)
        self.assertEqual(parsed[("pkg::bin", "flaky_test")], 2000)
        self.assertEqual(
            aggregate_by_name(parsed), {"slow_test": 1500, "flaky_test": 2000}
        )

    def test_empty_baseline_file_is_rejected(self) -> None:
        """An empty durations_ms object fails to load."""
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "baseline.json"
            path.write_text(json.dumps({"durations_ms": {}}), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "durations_ms is empty"):
                load_baseline(path)


class RealBaselineTests(unittest.TestCase):
    """Checked-in baseline balance and coverage invariants."""

    def test_checked_in_baseline_balances_within_tolerance(self) -> None:
        """Baseline shard sums stay within the stated tolerance."""
        durations = load_baseline(BASELINE)
        names = sorted(durations)
        self.assertGreater(len(names), 1000)
        # The balance assertion must never run on an empty/near-empty
        # baseline: fallback weights would pass it as count-equal sharding.
        self.assertEqual(assert_measured_coverage(names, durations), len(names))
        pairs = [("bin", name) for name in names]
        _shards, sums, _weights = assign_shards(pairs, durations, 6)
        mean = sum(sums) / len(sums)
        spread = (max(sums) - min(sums)) / mean
        self.assertLessEqual(
            spread,
            BALANCE_TOLERANCE,
            f"shard sums {sums} spread {spread:.4f} > {BALANCE_TOLERANCE}",
        )


class UpdateModeTests(unittest.TestCase):
    """Fail-closed --update-baseline CLI behavior."""

    def _run_update(
        self, log_texts: list[str], list_text: str
    ) -> tuple[subprocess.CompletedProcess[str], Path, str]:
        tmp = Path(tempfile.mkdtemp(prefix="rust-shard-update-"))
        self.addCleanup(shutil.rmtree, tmp, ignore_errors=True)
        baseline = tmp / "baseline.json"
        sentinel = "sentinel-baseline-bytes\n"
        baseline.write_text(sentinel, encoding="utf-8")
        list_file = tmp / "list.json"
        list_file.write_text(list_text, encoding="utf-8")
        logs = []
        for i, text in enumerate(log_texts):
            log = tmp / f"shard-{i + 1}.log"
            log.write_text(text, encoding="utf-8")
            logs.append(str(log))
        result = subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                "--update-baseline",
                "--baseline",
                str(baseline),
                "--source",
                "test fixture",
                "--logs",
                *logs,
                "--list-json",
                str(list_file),
            ],
            capture_output=True,
            text=True,
            cwd=REPO_ROOT,
            check=False,
        )
        return result, baseline, sentinel

    def test_empty_logs_fail_and_leave_baseline_untouched(self) -> None:
        """Zero-duration logs fail without writing."""
        result, baseline, sentinel = self._run_update(
            ["no test results here\n"], _list_output([("bin", "a")])
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("zero durations", result.stderr)
        self.assertEqual(baseline.read_text(encoding="utf-8"), sentinel)

    def test_mismatched_logs_fail_and_leave_baseline_untouched(self) -> None:
        """Missing/extra names fail with counts, no write."""
        log = " PASS [   0.010s] (1/2) bin a\n PASS [   0.010s] (2/2) bin ghost\n"
        result, baseline, sentinel = self._run_update(
            [log], _list_output([("bin", "a"), ("bin", "b")])
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing=1 extra=1", result.stderr)
        self.assertEqual(baseline.read_text(encoding="utf-8"), sentinel)

    def test_matching_logs_rewrite_baseline(self) -> None:
        """An exact log set rewrites the baseline successfully."""
        log = " PASS [   0.010s] (1/2) bin a\n PASS [   0.020s] (2/2) bin b\n"
        result, baseline, _sentinel = self._run_update(
            [log], _list_output([("bin", "a"), ("bin", "b")])
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        written = json.loads(baseline.read_text(encoding="utf-8"))
        self.assertEqual(written["durations_ms"], {"a": 10, "b": 20})

    def test_log_name_validation_counts_missing_and_extra(self) -> None:
        """Validation error reports missing/extra counts."""
        with self.assertRaisesRegex(ValueError, r"missing=1 extra=1"):
            assert_log_names_match_discovery({"a": 1, "ghost": 1}, ["a", "b"])



class PickerSelectionTests(unittest.TestCase):
    """The archive workflow shards exactly the picked test names."""

    def _run_picker(self, selected: str, shard: int) -> subprocess.CompletedProcess[str]:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            listed = base / "listed.json"
            listed.write_text(_list_output([("bin", "a"), ("bin", "b"), ("other", "a")]), encoding="utf-8")
            picked = base / "picked.txt"
            picked.write_text(selected, encoding="utf-8")
            baseline = base / "baseline.json"
            baseline.write_text(json.dumps({"durations_ms": {"a": 10, "b": 20}}), encoding="utf-8")
            return subprocess.run(
                [sys.executable, str(SCRIPT), "--list-json", str(listed),
                 "--baseline", str(baseline), "--only-file", str(picked),
                 "--shard", str(shard), "--shard-count", "2"],
                capture_output=True, text=True, check=False,
            )

    def test_selection_keeps_only_picked_name_and_allows_empty_shard(self) -> None:
        """The picked name occurs once; another shard can be empty."""
        first = self._run_picker("a\n", 1)
        second = self._run_picker("a\n", 2)
        self.assertEqual(first.returncode, 0, first.stderr)
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertEqual(first.stdout.splitlines(), ["a"])
        self.assertEqual(second.stdout, "")

    def test_unknown_and_empty_selection_fail_closed(self) -> None:
        """Invalid selections do not silently drop or add tests."""
        for selected in ("ghost\n", ""):
            with self.subTest(selected=selected):
                result = self._run_picker(selected, 1)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("picker selection", result.stderr)
                self.assertEqual(result.stdout, "")


if __name__ == "__main__":
    unittest.main()

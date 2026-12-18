"""The file size ratchet on fixture trees: new files <= 500, baselines only shrink."""

from __future__ import annotations

import importlib.util
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "check_file_size.py"
spec = importlib.util.spec_from_file_location("check_file_size", SCRIPT)
assert spec is not None and spec.loader is not None
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


class FileSizeRatchetTest(unittest.TestCase):
    """Ratchet behaviour on throwaway trees."""

    def setUp(self) -> None:
        """SetUp."""
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.root = Path(self._tmp.name)

    def write(self, path: str, lines: int) -> None:
        """Write."""
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text("x\n" * lines)

    def baseline(self, path: str, cap: int) -> None:
        """Baseline."""
        self.write(f"{check.BASELINE_DIR}/{check.record_name(path)}", 0)
        (self.root / check.BASELINE_DIR / check.record_name(path)).write_text(f"{path}\n{cap}\n")

    def run_check(
        self, base: dict[str, int] | None = None, main: dict[str, int] | None = None
    ) -> list[str]:
        """Run check."""
        return check.problems(check.sizes(self.root), check.read_baseline(self.root), base, main)

    def test_new_file_at_limit_passes_and_one_over_fails(self) -> None:
        """Test new file at limit passes and one over fails."""
        self.write("src/ok.rs", 500)
        self.assertEqual(self.run_check(), [])
        self.write("src/new.rs", 501)
        self.assertEqual(
            self.run_check(), ["src/new.rs: 501 lines, over the 500-line limit; split it"]
        )

    def test_baseline_file_may_not_grow(self) -> None:
        """Test baseline file may not grow."""
        self.baseline("src/big.py", 900)
        self.write("src/big.py", 900)
        self.assertEqual(self.run_check(), [])
        self.write("src/big.py", 901)
        self.assertEqual(
            self.run_check(), ["src/big.py: 901 lines, grew past its baseline of 900; split it"]
        )

    def test_growth_already_on_base_branch_is_not_attributed_to_this_change(self) -> None:
        """Upstream growth after the cap was recorded is allowed up to the base size."""
        self.baseline("src/big.py", 900)
        self.write("src/big.py", 901)
        self.assertEqual(self.run_check({"src/big.py": 901}), [])

    def test_growth_beyond_base_branch_still_fails(self) -> None:
        """A PR cannot hide its own growth behind a larger base-branch file."""
        self.baseline("src/big.py", 900)
        self.write("src/big.py", 902)
        self.assertEqual(
            self.run_check({"src/big.py": 901}),
            ["src/big.py: 902 lines, grew past its baseline of 901; split it"],
        )

    def test_stale_base_with_growth_on_main_is_allowed(self) -> None:
        """When base is stale but main has grown, allow growth to current main size.

        This simulates the stale-base fix: PR was created when file was at 900 lines,
        baseline was set to 900, but main has since grown to 950 lines. The PR's
        current file (still 900 lines) should pass because it's <= current main.
        """
        self.baseline("src/big.py", 900)
        self.write("src/big.py", 900)  # PR hasn't changed the file
        # Main has grown to 950 lines since PR was created
        self.assertEqual(self.run_check({"src/big.py": 900}, {"src/big.py": 950}), [])

    def test_pr_growth_at_main_size_passes(self) -> None:
        """A PR that grows to match main's size passes.

        If PR grows from main's 950 to 950 (same), it should pass.
        """
        self.baseline("src/big.py", 900)
        self.write("src/big.py", 950)  # PR matches main
        # cap = max(900, 0, 950) = 950
        # PR at 950 <= cap 950, passes
        self.assertEqual(self.run_check({}, {"src/big.py": 950}), [])

    def test_pr_growth_past_main_fails(self) -> None:
        """A PR that grows past main's size fails even if baseline allows it."""
        self.baseline("src/big.py", 900)
        self.write("src/big.py", 951)  # PR at 951, main is at 950
        # cap = max(900, 0, 950) = 950
        # PR at 951 > cap 950, should fail
        self.assertEqual(
            self.run_check({}, {"src/big.py": 950}),
            ["src/big.py: 951 lines, grew past its baseline of 950; split it"],
        )

    def test_stale_base_file_not_on_pr_base_but_on_main(self) -> None:
        """File exists on main but not at PR base SHA.

        This is the exact scenario from the issue: PR #7281 was created when
        comicvine_v2_http.rs was at 4751 lines, but main has since grown to
        4893 lines via merged #7280.
        """
        # Baseline was set at 4751 (when file was first introduced and hit the limit)
        self.baseline("src/big.py", 4751)
        # File is at 4751 lines in the PR (no PR changes)
        self.write("src/big.py", 4751)
        # File doesn't exist at stale PR base (simulated by empty dict for PR base)
        # But main has grown to 4893
        self.assertEqual(
            self.run_check({}, {"src/big.py": 4893}),
            [],  # Should pass because current (4751) <= main (4893)
        )

    def test_base_line_counts_reads_committed_file(self) -> None:
        """Base sizes come from the committed reference, not the working tree."""
        subprocess.run(["git", "init", "-q", str(self.root)], check=True)
        self.write("src/big.py", 901)
        subprocess.run(["git", "-C", str(self.root), "add", "src/big.py"], check=True)
        subprocess.run(
            [
                "git",
                "-C",
                str(self.root),
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-qm",
                "base",
            ],
            check=True,
        )
        self.write("src/big.py", 902)
        self.assertEqual(
            check.base_line_counts(self.root, "HEAD", ["src/big.py"]),
            {"src/big.py": 901},
        )

    def test_base_line_counts_missing_ref_fails_closed(self) -> None:
        """An unresolvable ref fails closed instead of silently skipping the cap."""
        subprocess.run(["git", "init", "-q", str(self.root)], check=True)
        self.write("src/big.py", 901)
        subprocess.run(["git", "-C", str(self.root), "add", "src/big.py"], check=True)
        subprocess.run(
            [
                "git",
                "-C",
                str(self.root),
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-qm",
                "base",
            ],
            check=True,
        )
        with self.assertRaises(SystemExit) as ctx:
            check.base_line_counts(self.root, "origin/main", ["src/big.py"])
        self.assertIn("origin/main", str(ctx.exception))

    def test_shrinking_without_lowering_baseline_passes(self) -> None:
        """A file under its cap never fails; the stale cap is only a note."""
        self.baseline("src/big.py", 900)
        self.write("src/big.py", 800)
        self.assertEqual(self.run_check(), [])
        (note,) = check.stale_notes(check.sizes(self.root), check.read_baseline(self.root))
        self.assertIn("can be lowered", note)

    def test_dropping_under_limit_or_deleting_passes(self) -> None:
        """Files at or under the limit, or deleted, never fail on a leftover record."""
        self.baseline("src/big.py", 900)
        self.write("src/big.py", 400)
        self.baseline("src/gone.py", 900)
        self.assertEqual(self.run_check(), [])

    def test_lower_baseline_lowers_and_deletes(self) -> None:
        """--lower lowers stale caps, deletes finished records, keeps current ones."""
        self.baseline("src/shrunk.py", 900)
        self.write("src/shrunk.py", 800)
        self.baseline("src/done.py", 900)
        self.write("src/done.py", 400)
        self.baseline("src/gone.py", 900)
        self.baseline("src/same.py", 700)
        self.write("src/same.py", 700)
        self.assertEqual(check.main(["--root", str(self.root), "--lower"]), 0)
        self.assertEqual(check.read_baseline(self.root), {"src/shrunk.py": 800, "src/same.py": 700})
        self.assertEqual(check.lower_baseline(self.root), [])

    def test_generated_migration_fixture_and_vendor_paths_are_ignored(self) -> None:
        """Test generated migration fixture and vendor paths are ignored."""
        for path in (
            "frontend/src/generated/api.ts",
            "native/contracts/schema.ts",
            "native/migrate/migrations/V1__init.sql",
            "tests/fixtures/schema.sql",
            "frontend/node_modules/pkg/index.js",
            "vendor/lib.py",
            "frontend/dist/app.js",
            "docs/api/thing.openapi.json",
            "uv.lock",
            "notes.md",
        ):
            self.write(path, 2000)
        self.assertEqual(self.run_check(), [])

    def test_cli_exit_codes(self) -> None:
        """Test cli exit codes."""
        self.write("a.ts", 501)
        self.assertEqual(check.main(["--root", str(self.root)]), 1)
        check.main(["--root", str(self.root), "--rebaseline"])
        self.assertEqual(check.main(["--root", str(self.root)]), 0)

    def test_repository_passes(self) -> None:
        """Test repository passes."""
        self.assertEqual(check.main([]), 0)


if __name__ == "__main__":
    unittest.main()

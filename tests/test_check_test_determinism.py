"""Tests for the test-determinism guard (burn-down issues #7150-#7152)."""

from __future__ import annotations

import importlib.util
import io
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT_PATH = ROOT / "scripts" / "check_test_determinism.py"
SPEC = importlib.util.spec_from_file_location("check_test_determinism", SCRIPT_PATH)
assert SPEC and SPEC.loader
guard = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = guard
SPEC.loader.exec_module(guard)

# The scope tests own the helpers that render and run the real CI Summary shell.
SCOPE_TESTS_SPEC = importlib.util.spec_from_file_location(
    "ci_scope_tests", ROOT / "scripts" / "test_factory_ci_scope.py"
)
assert SCOPE_TESTS_SPEC and SCOPE_TESTS_SPEC.loader
scope_tests = importlib.util.module_from_spec(SCOPE_TESTS_SPEC)
SCOPE_TESTS_SPEC.loader.exec_module(scope_tests)

def write(path: Path, content: str) -> None:
    """Write UTF-8 content, creating parent directories as needed."""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def run_guard(*args: str) -> tuple[int, str, str]:
    """Run the real CLI and capture its exit code and output streams."""
    stdout = io.StringIO()
    stderr = io.StringIO()
    with redirect_stdout(stdout), redirect_stderr(stderr):
        result = guard.main(list(args))
    return result, stdout.getvalue(), stderr.getvalue()


class TestDeterminismGuardTests(unittest.TestCase):
    """Exercise pattern detection, scope, and CI wiring."""

    def temporary_root(self) -> Path:
        """Create an isolated directory cleaned up after the test."""
        temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(temporary_directory.cleanup)
        return Path(temporary_directory.name)

    def test_rust_sleep_caught(self) -> None:
        """tokio/thread/bare sleep calls in Rust tests are banned."""
        root = self.temporary_root()
        write(
            root / "native/roll-service/tests/example.rs",
            "async fn f() {\n"
            "    tokio::time::sleep(Duration::from_millis(10)).await;\n"
            "    std::thread::sleep(Duration::from_millis(1));\n"
            "    sleep(Duration::from_millis(5)).await;\n"
            "}\n",
        )
        hits = guard.collect_hits(root)
        self.assertEqual([hit.pattern for hit in hits], [guard.RUST_SLEEP] * 3)
        self.assertEqual([hit.line for hit in hits], [2, 3, 4])

    def test_rust_elapsed_assert_caught(self) -> None:
        """Same-line, multi-line and let-bound elapsed assertions are banned."""
        root = self.temporary_root()
        write(
            root / "native/roll-service/tests/example.rs",
            "fn f() {\n"
            "    assert!(started.elapsed() < Duration::from_secs(2));\n"
            "    assert!(\n"
            "        started.elapsed() < Duration::from_secs(2),\n"
            '        "bounded"\n'
            "    );\n"
            "    let elapsed = started.elapsed();\n"
            "    assert!(elapsed >= Duration::from_millis(100));\n"
            "}\n",
        )
        hits = guard.collect_hits(root)
        self.assertEqual([hit.pattern for hit in hits], [guard.RUST_ELAPSED] * 3)
        self.assertEqual([hit.line for hit in hits], [2, 4, 7])

    def test_every_browser_test_and_helper_is_scanned(self) -> None:
        """Specs, audits, shared helpers and other native crates have no gap."""
        root = self.temporary_root()
        for relative in (
            "frontend/src/test/example.spec.ts",
            "frontend/src/test/example.audit.ts",
            "frontend/src/test/exampleFixtures.ts",
            "frontend/src/test/harness/helper.tsx",
        ):
            write(
                root / relative,
                "test.setTimeout(60_000)\n"
                "await page.waitForTimeout(500)\n"
                "await new Promise((resolve) => setTimeout(resolve, 500))\n",
            )
        write(root / "native/migrate/tests/support/helper.rs", "tokio::time::sleep(pause).await;\n")
        found = {(hit.path, hit.line, hit.pattern) for hit in guard.collect_hits(root)}
        expected = {("native/migrate/tests/support/helper.rs", 1, guard.RUST_SLEEP)}
        for name in (
            "example.spec.ts",
            "example.audit.ts",
            "exampleFixtures.ts",
            "harness/helper.tsx",
        ):
            expected.add((f"frontend/src/test/{name}", 2, guard.FE_WAITFORTIMEOUT))
            expected.add((f"frontend/src/test/{name}", 3, guard.FE_REAL_SLEEP))
        self.assertEqual(found, expected)

    def test_production_rust_sleep_passes(self) -> None:
        """Production src sleeps are out of scope (legitimate backoff)."""
        root = self.temporary_root()
        write(
            root / "native/roll-service/src/worker.rs",
            "pub async fn retry() { tokio::time::sleep(backoff()).await; }\n",
        )
        self.assertEqual(guard.collect_hits(root), [])

    def test_db_rs_only_test_region_scanned(self) -> None:
        """db.rs production sleeps pass; test-module sleeps are caught."""
        root = self.temporary_root()
        write(
            root / "native/roll-service/src/db.rs",
            "async fn backoff() { tokio::time::sleep(delay()).await; }\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    async fn f() { tokio::time::sleep(ms(25)).await; }\n"
            "}\n",
        )
        hits = guard.collect_hits(root)
        self.assertEqual(len(hits), 1)
        self.assertEqual(hits[0].path, "native/roll-service/src/db.rs")
        self.assertEqual(hits[0].line, 4)
        self.assertEqual(hits[0].pattern, guard.RUST_SLEEP)

    def test_fake_timer_usage_passes(self) -> None:
        """Fake-timer APIs are deterministic and must not be flagged."""
        root = self.temporary_root()
        write(
            root / "frontend/src/unit/Example.test.tsx",
            "vi.useFakeTimers()\n"
            "vi.advanceTimersByTime(1000)\n"
            "await vi.advanceTimersByTimeAsync(0)\n"
            "vi.runAllTimers()\n"
            "vi.setSystemTime(new Date(0))\n",
        )
        self.assertEqual(guard.collect_hits(root), [])

    def test_frontend_wall_clock_patterns_caught(self) -> None:
        """Real setTimeout, Date.now and performance.now are all banned."""
        root = self.temporary_root()
        write(
            root / "frontend/src/unit/Example.test.tsx",
            "await new Promise((r) => setTimeout(r, 50))\n"
            "const before = Date.now()\n"
            "const stamp = performance.now()\n",
        )
        hits = guard.collect_hits(root)
        self.assertEqual(
            [(hit.line, hit.pattern) for hit in hits],
            [
                (1, guard.FE_SETTIMEOUT),
                (2, guard.FE_DATE_NOW),
                (3, guard.FE_PERFORMANCE_NOW),
            ],
        )

    def test_audit_pause_at_from_running_clock_caught(self) -> None:
        """Old audit pauseAt code that reads the moving clock must fail."""
        root = self.temporary_root()
        relative = "frontend/src/test/old.audit.ts"
        write(
            root / relative,
            "await page.clock.install()\n"
            "await page.clock.pauseAt(new Date(await page.evaluate(() => Date.now()) + 100))\n"
            "await page.clock.pauseAt(new Date(Date.now() + 100))\n"
            "await page.clock.pauseAt(new Date())\n",
        )
        hits = guard.collect_hits(root)
        self.assertEqual(
            [(hit.line, hit.pattern) for hit in hits],
            [
                (2, guard.FE_PAUSEAT_RUNNING_CLOCK),
                (3, guard.FE_PAUSEAT_RUNNING_CLOCK),
                (4, guard.FE_PAUSEAT_RUNNING_CLOCK),
            ],
        )

    def test_audit_pause_at_fixed_clock_passes(self) -> None:
        """A constant pause target and an explicit timestamp pass."""
        root = self.temporary_root()
        relative = "frontend/src/test/fixed.audit.ts"
        write(
            root / relative,
            "await page.clock.pauseAt(CLOCK_PAUSED)\n"
            "await page.clock.pauseAt(new Date('2026-01-01T00:10:00Z'))\n"
            "await page.clock.pauseAt(new Date(0))\n",
        )
        self.assertEqual(guard.collect_hits(root), [])

    def test_audit_wait_for_timeout_caught(self) -> None:
        """A fixed sleep in a screen test must fail the guard (#7759)."""
        root = self.temporary_root()
        relative = "frontend/src/test/sleepy.audit.ts"
        write(
            root / relative,
            "await page.waitForTimeout(500)\n"
            "// waitForTimeout( in prose is not a hit\n",
        )
        hits = guard.collect_hits(root)
        self.assertEqual(
            [(hit.line, hit.pattern) for hit in hits],
            [(1, guard.FE_WAITFORTIMEOUT)],
        )

    def test_audit_real_sleep_caught(self) -> None:
        """A real sleep in a screen test fails the guard; the test time limit does not (#7759)."""
        root = self.temporary_root()
        relative = "frontend/src/test/held.audit.ts"
        write(
            root / relative,
            "import { setTimeout as delay } from 'node:timers/promises'\n"
            "await new Promise((resolve) => setTimeout(resolve, 2000))\n"
            "test.setTimeout(60_000)\n"
            "await page.clock.runFor(2000)\n"
            "import { setInterval } from \"timers\"\n"
            "// setTimeout( in prose is not a hit\n",
        )
        hits = guard.collect_hits(root)
        self.assertEqual(
            [(hit.line, hit.pattern) for hit in hits],
            [
                (1, guard.FE_REAL_SLEEP),
                (2, guard.FE_REAL_SLEEP),
                (5, guard.FE_REAL_SLEEP),
            ],
        )

    def test_comment_marker_in_string_does_not_hide_code(self) -> None:
        """A glob like '/**' in a string must not hide a later sleep (#7759)."""
        root = self.temporary_root()
        write(
            root / "frontend/src/test/glob.audit.ts",
            "await page.route('https://cdn.example.test/**', (route) => route.fulfill())\n"
            "await page.waitForTimeout(200)\n"
            "const path = \"a/*b\" // a /* real */ comment\n"
            "await page.waitForTimeout(100)\n",
        )
        write(
            root / "native/roll-service/tests/glob.rs",
            "fn f<'a>(x: &'a str) { let g = \"/assets/**\"; }\n"
            "std::thread::sleep(Duration::from_millis(5));\n",
        )
        hits = guard.collect_hits(root)
        self.assertEqual(
            sorted((hit.path.rsplit("/", 1)[-1], hit.line, hit.pattern) for hit in hits),
            [
                ("glob.audit.ts", 2, guard.FE_WAITFORTIMEOUT),
                ("glob.audit.ts", 4, guard.FE_WAITFORTIMEOUT),
                ("glob.rs", 2, guard.RUST_SLEEP),
            ],
        )

    def test_audit_real_sleep_caught(self) -> None:
        """A real sleep in a screen test fails the guard; the test time limit does not (#7759)."""
        root = self.temporary_root()
        relative = "frontend/src/test/held.audit.ts"
        write(
            root / relative,
            "import { setTimeout as delay } from 'node:timers/promises'\n"
            "await new Promise((resolve) => setTimeout(resolve, 2000))\n"
            "test.setTimeout(60_000)\n"
            "await page.clock.runFor(2000)\n"
            "import { setInterval } from \"timers\"\n"
            "// setTimeout( in prose is not a hit\n"
            "window.setTimeout(resolve, 2000)\n"
            "globalThis.setTimeout(resolve, 2000)\n"
            "setInterval(poll, 50)\n",
        )
        hits = guard.collect_hits(root)
        self.assertEqual(
            [(hit.line, hit.pattern) for hit in hits],
            [(line, guard.FE_AUDIT_REAL_SLEEP) for line in (1, 2, 5, 7, 8, 9)],
        )
        failures = self.failures_for(root)
        self.assertEqual(len(failures), 6)
        self.assertIn("non-allowlisted fe-audit-real-sleep", failures[0])

    def test_comment_marker_in_string_does_not_hide_code(self) -> None:
        """A glob like '/**' in a string must not hide a later sleep (#7759)."""
        root = self.temporary_root()
        write(
            root / "frontend/src/test/glob.audit.ts",
            "await page.route('https://cdn.example.test/**', (route) => route.fulfill())\n"
            "await page.waitForTimeout(200)\n"
            "const path = \"a/*b\" // a /* real */ comment\n"
            "await page.waitForTimeout(100)\n",
        )
        write(
            root / "native/roll-service/tests/glob.rs",
            "fn f<'a>(x: &'a str) { let g = \"/assets/**\"; }\n"
            "std::thread::sleep(Duration::from_millis(5));\n",
        )
        hits = guard.collect_hits(root)
        self.assertEqual(
            sorted((hit.path.rsplit("/", 1)[-1], hit.line, hit.pattern) for hit in hits),
            [
                ("glob.audit.ts", 2, guard.FE_WAITFORTIMEOUT),
                ("glob.audit.ts", 4, guard.FE_WAITFORTIMEOUT),
                ("glob.rs", 2, guard.RUST_SLEEP),
            ],
        )

    def test_comment_mentions_pass(self) -> None:
        """Prose mentioning a banned call is not a hit."""
        root = self.temporary_root()
        write(
            root / "native/roll-service/tests/example.rs",
            "// no thread::sleep( here, condition wait instead\n"
            "/* tokio::time::sleep(Duration::ZERO) in a block comment */\n"
            "fn f() {}\n",
        )
        write(
            root / "frontend/src/unit/Example.test.tsx",
            "/**\n"
            " * This replaces a fixed `setTimeout(resolve, 100)` sleep.\n"
            " */\n"
            "expect(1).toBe(1) // Date.now( in a trailing comment\n",
        )
        self.assertEqual(guard.collect_hits(root), [])

    def test_non_test_frontend_files_pass(self) -> None:
        """Production frontend debounce timers are out of scope."""
        root = self.temporary_root()
        write(
            root / "frontend/src/unit/debounce.ts",
            "export const later = () => setTimeout(run, 100)\n",
        )
        self.assertEqual(guard.collect_hits(root), [])

    def test_real_repository_tree_passes(self) -> None:
        """The actual tree has no hit at all."""
        result, stdout, _ = run_guard("--root", str(ROOT))
        self.assertEqual(result, 0)
        self.assertIn("0 hits", stdout)

    def test_cli_reports_hit(self) -> None:
        """CLI output names the file, line and pattern for a new offence."""
        root = self.temporary_root()
        write(
            root / "native/roll-service/tests/bad.rs",
            "fn f() { started.elapsed(); }\n",
        )
        result, _, stderr = run_guard("--root", str(root))
        self.assertEqual(result, 1)
        self.assertIn(
            "native/roll-service/tests/bad.rs:1: rust-elapsed",
            stderr,
        )

    def test_required_ci_wiring(self) -> None:
        """CI runs this guard's tests and the guard on candidate and head."""
        workflow = (ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
        action = (
            ROOT / ".github" / "actions" / "test-determinism-guard" / "action.yml"
        ).read_text(encoding="utf-8")
        summary = workflow.split("  check-all-jobs:\n", 1)[1]
        needs_line = next(line for line in summary.splitlines() if "needs:" in line)

        self.assertIn("  test-determinism-guard:\n", workflow)
        self.assertIn("test-determinism-guard", needs_line)
        self.assertIn(
            "test_determinism_guard_result: ${{ needs.test-determinism-guard.result }}",
            summary,
        )
        self.assertIn("python3 scripts/check_test_determinism.py\n", action)
        self.assertIn('git archive "$HEAD_SHA"', action)
        self.assertIn(
            'python3 scripts/check_test_determinism.py --root "$head_tree"',
            action,
        )
        self.assertIn(
            "python3 -m unittest discover -s tests -p test_check_test_determinism.py",
            action,
        )

    def test_ci_summary_fails_without_a_green_guard(self) -> None:
        """The real CI Summary shell needs this guard, on the factory path too."""
        script = scope_tests._ci_summary_script()
        for fast_only, scope in (("false", "full"), ("false", "rust"), ("true", "factory")):
            for result, expected in (
                ("success", 0), ("failure", 1), ("cancelled", 1), ("skipped", 1), ("", 1),
            ):
                with self.subTest(scope=scope, result=result):
                    rendered = scope_tests._render_summary(
                        script, fast_only, "success", scope=scope,
                        results={"test-determinism-guard": result},
                    )
                    summary = subprocess.run(
                        ["bash", "-c", rendered], capture_output=True, text=True, check=False,
                    )
                    self.assertEqual(summary.returncode, expected, summary.stdout)


if __name__ == "__main__":
    unittest.main()

"""Factory-only CI may not skip application or pipeline changes."""
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from factory_ci_scope import classify, factory_only


class FactoryScopeTests(unittest.TestCase):
    """Verify fast path accepts only factory-infrastructure changes."""
    def test_factory_only_changes(self) -> None:
        """Whitelisted factory code and workflow paths qualify."""
        self.assertTrue(factory_only([
            ".github/workflows/fixed-model-factory-dispatch.yml",
            ".github/workflows/free-model-factory-entry.yml",
            ".github/scripts/factory-work-controller.py",
            "scripts/factory-run",
        ]))
        self.assertTrue(factory_only([".github/workflows/factory-issue-wakeup.yml"]))
        self.assertTrue(factory_only([".github/actions/factory-state-cache/action.yml"]))

    def test_mixed_changes_must_run_full_ci(self) -> None:
        """Application, deployment and policy paths force full CI."""
        for path in (
            "frontend/src/App.tsx", "crates/comicpile/src/lib.rs",
            "migrations/0001.sql", "Cargo.lock", "Dockerfile.ci",
            ".github/workflows/ci.yml", "scripts/factory_ci_scope.py",
            ".github/workflows/deploy-production.yml", "AGENTS.md",
            "scripts/something_factory_important.py", ".github/scripts/auth.py",
            ".github/workflows/factory-service.yml/../ci.yml",
        ):
            with self.subTest(path=path):
                self.assertFalse(factory_only([".github/scripts/factory_opencode_go.py", path]))


    def test_git_rename_from_frontend_to_factory_cannot_use_fast_path(self) -> None:
        """Git move detection must expose both ends of a cross-scope rename."""
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.run(["git", "init", "-q", str(repo)], check=True)
            old = repo / "frontend/src/App.tsx"
            new = repo / "docs/factory/App.tsx"
            old.parent.mkdir(parents=True)
            old.write_text("export const App = 42;\n")
            subprocess.run(["git", "-C", str(repo), "add", "."], check=True)
            subprocess.run([
                "git", "-C", str(repo), "-c", "user.name=CI",
                "-c", "user.email=ci@example.invalid", "commit", "-qm", "base",
            ], check=True)
            new.parent.mkdir(parents=True)
            old.rename(new)
            subprocess.run(["git", "-C", str(repo), "add", "-A"], check=True)
            paths = subprocess.run([
                "git", "-C", str(repo), "diff", "--cached", "--no-renames",
                "--name-only", "-z",
            ], capture_output=True, check=True).stdout
            names = [part.decode() for part in paths.split(b"\0") if part]
            self.assertEqual(sorted(names), ["docs/factory/App.tsx", "frontend/src/App.tsx"])
            self.assertFalse(factory_only(names))

    def test_empty_and_unsafe(self) -> None:
        """No-diff and directory traversal cases cannot bypass full CI."""
        self.assertFalse(factory_only([]))
        self.assertFalse(factory_only(["../.github/scripts/factory_a.py"]))
        self.assertFalse(factory_only(["/.github/scripts/factory_a.py"]))


def _ci_summary_script() -> str:
    """Return the runnable bash body of the real CI Summary action step."""
    action = (
        Path(__file__).resolve().parents[1]
        / ".github/actions/ci-summary/action.yml"
    ).read_text()
    body = action.split("      run: |\n", 1)[1]
    lines: list[str] = []
    for line in body.splitlines():
        if line.strip() and not line.startswith("        "):
            break
        lines.append(line[8:] if line.startswith("        ") else "")
    return "\n".join(lines)


def _render_summary(
    script: str,
    fast_only: str,
    rust_result: str,
    scope: str = "success",
    results: dict[str, str] | None = None,
) -> str:
    """Render GitHub expression placeholders in the summary script for a test case."""
    values = {
        "inputs.fast_only": fast_only,
        "inputs.scope": scope,
    }
    rendered_results = results or {}

    def replace(match: re.Match[str]) -> str:
        key = match.group(1).strip()
        if key in values:
            return values[key]
        result_match = re.fullmatch(r"inputs\.([a-z_]+)_result", key)
        if result_match:
            job = result_match.group(1).replace("_", "-")
            if job in rendered_results:
                return rendered_results[job]
            if job == "native-rust-roll":
                return rust_result
            return "success"
        return "success"

    return re.sub(r"\$\{\{\s*([^}]+?)\s*\}\}", replace, script)


class RequiredRustGateTests(unittest.TestCase):
    """Regression for #5617: red Native Rust Roll with green CI Summary.

    #5617 merged because Native Rust Roll was a separate optional workflow while
    CI Summary only aggregated its own needs. Rust evidence now runs inside the
    required workflow, so a red suite can no longer be silently ignored.
    """

    def test_native_suite_is_a_required_same_run_dependency(self) -> None:
        """CI Summary must require this run's current-commit Rust suite."""
        # Editing the Rust suite itself must force full CI, not the fast path.
        self.assertFalse(factory_only([".github/workflows/rust-roll.yml"]))
        workflows = Path(__file__).resolve().parents[1] / ".github/workflows"
        ci = (workflows / "ci.yml").read_text()
        rust = (workflows / "rust-roll.yml").read_text()
        summary_action = (
            workflows.parent / "actions" / "ci-summary" / "action.yml"
        ).read_text()

        caller = ci.split("  native-rust-roll:\n", 1)[1].split("\n  rust-ingress:\n", 1)[0]
        self.assertIn("factory-scope", caller.split("needs: [", 1)[1].split("]", 1)[0])
        self.assertIn("if: needs.factory-scope.outputs.fast_only != 'true'", caller)
        self.assertIn("uses: ./.github/workflows/rust-roll.yml", caller)

        summary = ci.split("  check-all-jobs:\n", 1)[1]
        needs = summary.split("needs: [", 1)[1].split("]", 1)[0]
        self.assertIn("native-rust-roll", needs)
        # The fast-fail guard and the vitest shards are required jobs too.
        for job in ("anti-slop", "frontend-unit-test-shards", "frontend-unit-tests"):
            input_name = job.replace("-", "_") + "_result"
            with self.subTest(job=job):
                self.assertIn(job, needs)
                self.assertIn(
                    '[ "${{ inputs.' + input_name + ' }}" != "success" ]',
                    summary_action,
                )
        # A result that is failed, cancelled, skipped, empty (never reported)
        # or from a superseded head is not success and must fail the summary.
        self.assertIn(
            '[ "${{ inputs.native_rust_roll_result }}" != "success" ]',
            summary_action,
        )

        # A reusable same-run call with a current-commit checkout prevents an
        # earlier green run at another SHA from authorizing this candidate.
        self.assertIn("workflow_call:", rust)
        self.assertIn("github.event.pull_request.head.sha || github.sha", rust)
        self.assertIn('git -C "$GITHUB_WORKSPACE" rev-parse HEAD', rust)
        # Without this, a standalone pull_request trigger is an optional shadow
        # check that CI Summary can ignore even when it fails.
        self.assertNotIn("  pull_request:\n    paths:", rust)

        # Criterion 5 of #5678: the obsolete Python parity oracle deleted by
        # #5641 must stay gone. Restoring it would mask a real Rust regression
        # behind a stale cross-language comparison.
        parity_oracle = (
            Path(__file__).resolve().parents[1]
            / "native/roll-service/parity/test_http_roll_resources.py"
        )
        self.assertFalse(parity_oracle.exists(), "obsolete parity oracle must not return")

    def test_actual_summary_fails_closed_on_missing_or_red_rust(self) -> None:
        """The real summary shell blocks red, cancelled, skipped and missing Rust."""
        script = _ci_summary_script()
        cases = (
            ("false", "success", 0),
            ("false", "failure", 1),
            ("false", "cancelled", 1),
            ("false", "skipped", 1),
            ("false", "", 1),
            ("true", "skipped", 0),
            ("true", "failure", 0),
        )
        for fast_only, rust_result, expected in cases:
            with self.subTest(fast_only=fast_only, rust_result=rust_result):
                rendered = _render_summary(script, fast_only, rust_result)
                result = subprocess.run(
                    ["bash", "-c", rendered],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(result.returncode, expected, result.stdout + result.stderr)


class ClassifyTests(unittest.TestCase):
    """Path scopes must be exact: one area per diff, any doubt is full CI."""

    def test_factory_only_scope(self) -> None:
        """Factory paths classify as factory_only."""
        self.assertEqual(classify(["scripts/factory-run"]), "factory_only")
        self.assertEqual(classify(["docs/factory/runbook.md"]), "factory_only")

    def test_frontend_only_scope(self) -> None:
        """Pure frontend diffs classify as frontend_only."""
        self.assertEqual(classify([
            "frontend/src/App.tsx",
            "frontend/src/unit/RollPage.test.tsx",
            "frontend/package.json",
            "frontend/public/robots.txt",
        ]), "frontend_only")

    def test_rust_only_scope(self) -> None:
        """Pure native/api diffs classify as rust_only."""
        self.assertEqual(classify([
            "native/roll-service/src/lib.rs",
            "native/migrate/migrations/U1__x.sql",
            "api/native_api.rs",
        ]), "rust_only")

    def test_docs_only_scope(self) -> None:
        """Pure docs diffs classify as docs_only."""
        self.assertEqual(classify([
            "docs/FRONTEND_VISUAL_GRAMMAR.md",
            "docs/issue-plans/123.md",
        ]), "docs_only")

    def test_mixed_and_unknown_are_full(self) -> None:
        """Mixed areas, root config and cross-cutting paths force full CI."""
        mixed = [
            ["frontend/src/App.tsx", "native/roll-service/src/lib.rs"],
            ["frontend/src/App.tsx", "docs/guide.md"],
            ["native/roll-service/src/lib.rs", "docs/guide.md"],
            ["scripts/factory-run", "frontend/src/App.tsx"],
            ["package.json"],
            ["pnpm-lock.yaml"],
            ["frontend/package.json", "pnpm-lock.yaml"],
            ["Cargo.toml"],
            ["Cargo.lock"],
            ["native/roll-service/src/lib.rs", "Cargo.lock"],
            ["Dockerfile.ci"],
            ["vercel.json"],
            ["Makefile"],
            ["AGENTS.md"],
            [".github/workflows/ci.yml"],
            ["tests/test_something.py"],
            ["scripts/check_file_size.py"],
        ]
        for paths in mixed:
            with self.subTest(paths=paths):
                self.assertEqual(classify(paths), "full")

    def test_generated_snapshot_and_route_fragments_are_full(self) -> None:
        """Paths owned by cross-area guards can never ride a scoped path."""
        for paths in (
            ["frontend/src/generated/openapi.json"],
            ["frontend/src/App.tsx", "frontend/src/generated/openapi.json"],
            ["docs/api/route-fragments/threads.json"],
            ["docs/guide.md", "docs/api/route-fragments/threads.json"],
        ):
            with self.subTest(paths=paths):
                self.assertEqual(classify(paths), "full")

    def test_empty_unsafe_and_odd_paths(self) -> None:
        """Empty diffs and unsafe spellings fail open to full CI."""
        self.assertEqual(classify([]), "full")
        for path in (
            "../frontend/src/App.tsx",
            "/frontend/src/App.tsx",
            "frontend/../native/roll-service/src/lib.rs",
            "frontend\\src\\App.tsx",
            "",
            "frontend",
            "native",
            "./frontend/src/App.tsx",
        ):
            with self.subTest(path=path):
                self.assertEqual(classify([path]), "full")

    def test_spaces_unicode_and_renames(self) -> None:
        """NUL-delimited names keep spaces/unicode; renames expose both ends."""
        self.assertEqual(
            classify(["frontend/src/my component — café.tsx"]), "frontend_only",
        )
        # Both ends of a cross-scope rename under --no-renames: mixed areas.
        self.assertEqual(classify([
            "frontend/src/Moved.tsx", "native/roll-service/src/moved.rs",
        ]), "full")
        # In-area rename stays in scope; deletion-only diffs classify too.
        self.assertEqual(classify([
            "frontend/src/Old.tsx", "frontend/src/New.tsx",
        ]), "frontend_only")
        self.assertEqual(classify(["docs/removed.md"]), "docs_only")


class ScopedSummaryTests(unittest.TestCase):
    """CI Summary accepts scope-skipped jobs only inside their own scope."""

    def _run_summary(self, scope: str, results: dict[str, str]) -> int:
        script = _ci_summary_script()
        rendered = _render_summary(script, "false", "success", scope=scope, results=results)
        result = subprocess.run(
            ["bash", "-c", rendered], capture_output=True, text=True, check=False,
        )
        return result.returncode

    def test_frontend_only_skips_rust_heavy_jobs(self) -> None:
        """Frontend scope passes with Rust jobs skipped, fails on their failure."""
        skipped = {
            "build-fork": "skipped",  # same-repo PR: build runs, fork build does not
            "native-rust-roll": "skipped",
            "production-runtime-migrations": "skipped",
        }
        self.assertEqual(self._run_summary("frontend_only", skipped), 0)
        for job in skipped:
            if job == "build-fork":
                continue
            with self.subTest(failed=job):
                self.assertEqual(
                    self._run_summary("frontend_only", {**skipped, job: "failure"}), 1,
                )
        # Frontend-side required jobs may not be skipped on this scope.
        self.assertEqual(
            self._run_summary("frontend_only", {**skipped, "ui-audit": "skipped"}), 1,
        )
        self.assertEqual(
            self._run_summary("frontend_only", {**skipped, "rust-ingress": "skipped"}), 1,
        )

    def test_rust_only_skips_frontend_and_python_jobs(self) -> None:
        """Rust scope passes with frontend jobs skipped, fails on their failure."""
        skipped = {
            "build-fork": "skipped",
            "frontend-typecheck": "skipped",
            "python-lint": "skipped",
            "python-typecheck": "skipped",
            "frontend-unit-test-shards": "skipped",
            "frontend-unit-tests": "skipped",
            "ui-audit": "skipped",
        }
        self.assertEqual(self._run_summary("rust_only", skipped), 0)
        self.assertEqual(
            self._run_summary("rust_only", {**skipped, "frontend-typecheck": "failure"}), 1,
        )
        # Rust-side jobs are required here; skipping them must fail closed.
        self.assertEqual(
            self._run_summary("rust_only", {**skipped, "native-rust-roll": "skipped"}), 1,
        )
        self.assertEqual(
            self._run_summary("rust_only", {**skipped, "production-runtime-migrations": "skipped"}), 1,
        )

    def test_docs_only_skips_all_heavy_jobs(self) -> None:
        """Docs scope passes with heavy jobs skipped, fails on guard failure."""
        skipped = {
            "build": "skipped",
            "build-fork": "skipped",
            "native-rust-roll": "skipped",
            "rust-ingress": "skipped",
            "production-runtime-migrations": "skipped",
            "frontend-typecheck": "skipped",
            "python-lint": "skipped",
            "python-typecheck": "skipped",
            "frontend-unit-test-shards": "skipped",
            "frontend-unit-tests": "skipped",
            "ui-audit": "skipped",
        }
        self.assertEqual(self._run_summary("docs_only", skipped), 0)
        self.assertEqual(
            self._run_summary("docs_only", {**skipped, "docs-code-paths": "failure"}), 1,
        )
        self.assertEqual(
            self._run_summary("docs_only", {**skipped, "build": "failure"}), 1,
        )
        self.assertEqual(
            self._run_summary("docs_only", {**skipped, "script-guards": "skipped"}), 1,
        )

    def test_full_scope_still_requires_everything(self) -> None:
        """Full scope accepts no skipped required job."""
        skipped = {"build-fork": "skipped", "frontend-unit-tests": "skipped"}
        self.assertEqual(self._run_summary("full", skipped), 1)
        self.assertEqual(self._run_summary("full", {"build-fork": "skipped"}), 0)


if __name__ == "__main__":
    unittest.main()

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
    scope: str = "full",
    results: dict[str, str] | None = None,
) -> str:
    """Render GitHub expression placeholders in the summary script for a test case."""
    values = {
        "inputs.fast_only": fast_only,
        "inputs.scope": scope,
    }
    for area in ("factory", "frontend", "rust"):
        touched = scope == "full" or area in scope.split()
        values[f"inputs.{area}"] = "true" if touched else "false"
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
                self.assertIn("${{ inputs." + input_name + " }}", summary_action)
        self.assertIn("${{ inputs.native_rust_roll_result }}", summary_action)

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
            ("true", "failure", 1),
        )
        for fast_only, rust_result, expected in cases:
            with self.subTest(fast_only=fast_only, rust_result=rust_result):
                scope = "factory" if fast_only == "true" else "full"
                rendered = _render_summary(script, fast_only, rust_result, scope=scope)
                result = subprocess.run(
                    ["bash", "-c", rendered],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(result.returncode, expected, result.stdout + result.stderr)


class ClassifyTests(unittest.TestCase):
    """A change runs the areas it touches; any doubt is full CI."""

    def _assert_areas(self, paths: list[str], *areas: str) -> None:
        with self.subTest(paths=paths):
            self.assertEqual(classify(paths), frozenset(areas))

    def test_single_areas(self) -> None:
        """A change inside one area names only that area."""
        self._assert_areas(["scripts/factory-run"], "factory")
        self._assert_areas(["docs/factory/runbook.md"], "factory")
        self._assert_areas([
            "frontend/src/App.tsx",
            "frontend/src/unit/RollPage.test.tsx",
            "frontend/package.json",
            "frontend/public/robots.txt",
        ], "frontend")
        self._assert_areas([
            "native/roll-service/src/lib.rs",
            "native/migrate/migrations/U1__x.sql",
            "api/native_api.rs",
        ], "rust")
        self._assert_areas(["docs/guide.md", "docs/issue-plans/123.md"], "guards")
        self._assert_areas([".file-size-baseline/native__x.rs.txt"], "guards")

    def test_areas_add_together(self) -> None:
        """Two areas run both, never everything; docs and size lists add nothing."""
        rust, web = "native/roll-service/src/lib.rs", "frontend/src/App.tsx"
        size = ".file-size-baseline/native__roll-service__src__lib.rs.txt"
        self._assert_areas([rust, web], "frontend", "rust")
        self._assert_areas([rust, size], "guards", "rust")
        self._assert_areas([web, "docs/guide.md"], "frontend", "guards")
        self._assert_areas(["scripts/factory-run", web], "factory", "frontend")

    def test_unknown_paths_are_full(self) -> None:
        """Root config and cross-cutting paths force full CI beside any area."""
        for path in (
            "package.json", "pnpm-lock.yaml", "Cargo.toml", "Cargo.lock", "build.rs",
            "Dockerfile.ci", "vercel.json", "Makefile", "AGENTS.md",
            ".github/workflows/ci.yml", ".github/workflows/rust-roll.yml",
            ".github/actions/ci-summary/action.yml",
            "tests/test_something.py", "scripts/check_file_size.py",
            "scripts/factory_ci_scope.py",
            # Cross-area guards own these.
            "frontend/src/generated/openapi.json",
            "docs/api/route-fragments/threads.json",
        ):
            self._assert_areas([path], "full")
            self._assert_areas([path, "native/roll-service/src/lib.rs"], "full")
            self._assert_areas([path, "docs/guide.md"], "full")

    def test_empty_unsafe_and_odd_paths(self) -> None:
        """Empty diffs and unsafe spellings fail open to full CI."""
        self._assert_areas([], "full")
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
            self._assert_areas([path], "full")
            self._assert_areas([path, "docs/guide.md"], "full")

    def test_spaces_unicode_and_renames(self) -> None:
        """NUL-delimited names keep spaces/unicode; renames expose both ends."""
        self._assert_areas(["frontend/src/my component — café.tsx"], "frontend")
        self._assert_areas(
            ["frontend/src/Moved.tsx", "native/roll-service/src/moved.rs"],
            "frontend", "rust",
        )


class ScopedSummaryTests(unittest.TestCase):
    """CI Summary accepts skipped jobs only outside the areas a change touches."""

    GUARDS = ("anti-slop", "script-guards", "workflow-guards",
              "test-determinism-guard", "docs-code-paths")
    SERVER = ("native-rust-roll", "production-runtime-migrations")
    WEBSITE = ("frontend-typecheck", "python-lint", "python-typecheck",
               "frontend-unit-test-shards", "frontend-unit-tests", "ui-audit")
    SHARED = ("build", "rust-ingress")
    FACTORY = ("factory-fast-contracts",)

    def _run_summary(self, scope: str, results: dict[str, str]) -> int:
        rendered = _render_summary(
            _ci_summary_script(), "false", "success", scope=scope,
            results={"build-fork": "skipped", **results},
        )
        return subprocess.run(
            ["bash", "-c", rendered], capture_output=True, text=True, check=False,
        ).returncode

    def test_each_area_set_requires_its_own_jobs_and_no_others(self) -> None:
        """Every needed job must succeed; an unneeded one may only be skipped."""
        everything = (*self.SHARED, *self.SERVER, *self.WEBSITE, *self.FACTORY)
        cases = {
            "guards": (),
            "guards rust": (*self.SHARED, *self.SERVER),
            "rust": (*self.SHARED, *self.SERVER),
            "frontend": (*self.SHARED, *self.WEBSITE),
            "frontend rust": (*self.SHARED, *self.SERVER, *self.WEBSITE),
            "factory rust": (*self.SHARED, *self.SERVER, *self.FACTORY),
            "factory guards": self.FACTORY,
            "full": everything,
        }
        for scope, needed in cases.items():
            skipped = {job: "skipped" for job in everything if job not in needed}
            with self.subTest(scope=scope):
                self.assertEqual(self._run_summary(scope, skipped), 0)
            for job in (*self.GUARDS, *needed):
                for result in ("failure", "cancelled", "skipped", ""):
                    with self.subTest(scope=scope, needed=job, result=result):
                        self.assertEqual(self._run_summary(scope, {**skipped, job: result}), 1)
            for job in skipped:
                with self.subTest(scope=scope, unneeded=job):
                    self.assertEqual(self._run_summary(scope, {**skipped, job: "failure"}), 1)

    def test_factory_fast_path_requires_its_guards(self) -> None:
        """The fast path skips product jobs, never the guards or contracts."""
        product = (*self.SHARED, *self.SERVER, *self.WEBSITE,
                   "build-fork", "anti-slop", "script-guards", "docs-code-paths")
        skipped = dict.fromkeys(product, "skipped")
        required = ("workflow-guards", "test-determinism-guard", *self.FACTORY)
        for job, expected in (("", 0), *((job, 1) for job in required)):
            with self.subTest(failed=job):
                rendered = _render_summary(
                    _ci_summary_script(), "true", "skipped", scope="factory",
                    results={**skipped, job: "failure"},
                )
                result = subprocess.run(["bash", "-c", rendered], capture_output=True, check=False)
                self.assertEqual(result.returncode, expected)

    def test_fork_image_build_satisfies_the_build(self) -> None:
        """A fork builds its own image, and one of the two builds must pass."""
        for scope in ("rust", "frontend", "full"):
            for fork, expected in (("success", 0), ("failure", 1), ("skipped", 1)):
                with self.subTest(scope=scope, fork=fork):
                    results = {"build": "skipped", "build-fork": fork}
                    self.assertEqual(self._run_summary(scope, results), expected)

    def test_lost_area_outputs_require_everything(self) -> None:
        """A missing area output means more checks, never fewer."""
        script = re.sub(r"\$\{\{ inputs\.(factory|frontend|rust) \}\}", "", _ci_summary_script())
        for job in (*self.SERVER, *self.WEBSITE):
            with self.subTest(job=job):
                rendered = _render_summary(script, "false", "success", results={job: "skipped"})
                result = subprocess.run(["bash", "-c", rendered], capture_output=True, check=False)
                self.assertEqual(result.returncode, 1)


if __name__ == "__main__":
    unittest.main()

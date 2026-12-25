"""The real factory-scope step classifies a pull request's own changes (#7840).

The step used to diff the tip of main against the pull request head, so files
that landed on main after the branch started counted as part of the pull
request. A website-only branch behind main therefore ran the full suite.
"""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path


def _factory_scope_script() -> str:
    """Return the runnable bash body of the real factory-scope classification step."""
    action = (
        Path(__file__).resolve().parents[1]
        / ".github/actions/factory-scope/action.yml"
    ).read_text()
    step = action.split("      id: paths\n", 1)[1]
    body = step.split("      run: |\n", 1)[1]
    lines: list[str] = []
    for line in body.splitlines():
        if line.strip() and not line.startswith("        "):
            break
        lines.append(line[8:] if line.startswith("        ") else "")
    return "\n".join(lines)


class FactoryScopeActionTests(unittest.TestCase):
    """Run the action's own shell against throwaway git repositories."""

    outputs: dict[str, str]

    def _git(self, repo: Path, *args: str) -> str:
        return subprocess.run(
            ["git", "-C", str(repo), *args],
            capture_output=True, check=True, text=True,
        ).stdout.strip()

    def _commit(self, repo: Path, message: str, files: dict[str, str]) -> str:
        for name, content in files.items():
            path = repo / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content)
        self._git(repo, "add", "-A")
        self._git(repo, "commit", "-qm", message)
        return self._git(repo, "rev-parse", "HEAD")

    def _repo(self, tmp: str) -> Path:
        repo = Path(tmp) / "repo"
        repo.mkdir()
        self._git(repo, "init", "-q", "-b", "main", ".")
        self._git(repo, "config", "user.name", "CI")
        self._git(repo, "config", "user.email", "ci@example.invalid")
        # The action fetches explicit SHAs from origin. GitHub allows that, and
        # this local origin is the repository itself.
        self._git(repo, "remote", "add", "origin", str(repo))
        self._git(repo, "config", "uploadpack.allowAnySHA1InWant", "true")
        # The action reads the classifier from the trusted base commit.
        (repo / "scripts").mkdir()
        (repo / "scripts" / "factory_ci_scope.py").write_text(
            (Path(__file__).resolve().parent / "factory_ci_scope.py").read_text(),
        )
        return repo

    def _run_action(self, repo: Path, event: str, base: str, head: str) -> str:
        runner = repo.parent / "runner"
        runner.mkdir(exist_ok=True)
        output = runner / "github-output"
        output.write_text("")
        env = {
            **os.environ,
            "GITHUB_EVENT_NAME": event,
            "BASE_SHA": base,
            "HEAD_SHA": head,
            "RUNNER_TEMP": str(runner),
            "GITHUB_OUTPUT": str(output),
        }
        result = subprocess.run(
            ["bash", "-c", _factory_scope_script()],
            cwd=repo, env=env, capture_output=True, text=True, check=False,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.outputs = dict(
            line.split("=", 1) for line in output.read_text().splitlines()
        )
        return self.outputs["scope"]

    def _behind_main(
        self, repo: Path, topic: dict[str, str], main: dict[str, str],
    ) -> tuple[str, str]:
        """Commit a topic branch, advance main past it, return (main tip, topic head)."""
        self._commit(repo, "base", {"docs/guide.md": "base\n"})
        self._git(repo, "checkout", "-qb", "topic")
        head = self._commit(repo, "topic", topic)
        self._git(repo, "checkout", "-q", "main")
        return self._commit(repo, "main moves on", main), head

    def test_pull_request_classifies_only_its_own_changes(self) -> None:
        """Main's later commits must not widen a pull request's scope (#7840)."""
        cases = (
            (
                {"frontend/src/App.tsx": "x\n"},
                {"native/roll-service/src/lib.rs": "x\n"},
                "frontend",
            ),
            (
                {"native/roll-service/src/lib.rs": "x\n"},
                {"frontend/src/App.tsx": "x\n"},
                "rust",
            ),
            (
                {"frontend/src/App.tsx": "x\n", "native/roll-service/src/lib.rs": "x\n"},
                {"docs/guide.md": "x\n", "Makefile": "x\n"},
                "frontend rust",
            ),
        )
        for topic, main, expected in cases:
            with self.subTest(expected=expected), tempfile.TemporaryDirectory() as tmp:
                repo = self._repo(tmp)
                base, head = self._behind_main(repo, topic, main)
                if expected == "frontend":
                    # The old base..head diff really did include main's backend file.
                    direct = self._git(
                        repo, "diff", "--no-renames", "--name-only", base, head,
                    )
                    self.assertIn("native/roll-service/src/lib.rs", direct)
                self.assertEqual(
                    self._run_action(repo, "pull_request", base, head), expected,
                )

    def test_empty_diff_unknown_path_and_no_merge_base_are_full(self) -> None:
        """Doubt still means full: nothing to classify, stray paths, split history."""
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._repo(tmp)
            base = self._commit(repo, "base", {"docs/guide.md": "base\n"})
            self.assertEqual(self._run_action(repo, "pull_request", base, base), "full")
            self._git(repo, "checkout", "-qb", "unknown")
            unknown = self._commit(repo, "unknown", {"mystery.txt": "x\n"})
            self.assertEqual(
                self._run_action(repo, "pull_request", base, unknown), "full",
            )
            self._git(repo, "checkout", "-q", "--orphan", "unrelated")
            self._git(repo, "rm", "-rf", ".")
            unrelated = self._commit(repo, "unrelated", {"docs/other.md": "x\n"})
            self.assertEqual(
                self._run_action(repo, "pull_request", base, unrelated), "full",
            )

    def test_push_is_quick_while_scheduled_and_manual_runs_are_full(self) -> None:
        """A merge reruns only quick checks; the full suite is scheduled (#7845)."""
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._repo(tmp)
            base = self._commit(repo, "base", {"docs/guide.md": "base\n"})
            head = self._commit(
                repo, "both areas",
                {"frontend/src/App.tsx": "x\n", "native/roll-service/src/lib.rs": "x\n"},
            )
            self.assertEqual(self._run_action(repo, "push", base, head), "guards")
            self.assertEqual(self._run_action(repo, "schedule", "", head), "full")
            self.assertEqual(self._run_action(repo, "workflow_dispatch", "", head), "full")

    def _with_classifier(self, printed: str) -> str:
        """Run a website change against a base whose classifier prints ``printed``."""
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._repo(tmp)
            base = self._commit(repo, "base", {
                "scripts/factory_ci_scope.py": f"print({printed!r})\n",
            })
            head = self._commit(repo, "topic", {"frontend/src/App.tsx": "x\n"})
            return self._run_action(repo, "pull_request", base, head)

    def test_area_outputs_follow_the_scope(self) -> None:
        """Each area output is 'false' only when the change leaves it alone."""
        cases = {
            "rust": ("false", "false", "true", "false"),
            "guards rust": ("false", "false", "true", "false"),
            "frontend rust": ("false", "true", "true", "false"),
            "factory": ("true", "false", "false", "true"),
            "factory rust": ("true", "false", "true", "false"),
            "guards": ("false", "false", "false", "false"),
            "full": ("true", "true", "true", "false"),
        }
        for printed, expected in cases.items():
            with self.subTest(printed=printed):
                self.assertEqual(self._with_classifier(printed), printed)
                self.assertEqual(expected, tuple(
                    self.outputs[name] for name in ("factory", "frontend", "rust", "fast_only")
                ))

    def test_older_base_and_unknown_answers(self) -> None:
        """A base before area sets keeps its meaning; nonsense is full."""
        cases = {
            "rust_only": "rust", "frontend_only": "frontend", "docs_only": "guards",
            "factory_only": "factory", "true": "factory", "false": "full",
            "": "full", "rust mystery": "full", "mystery_only": "full", "*": "full",
        }
        for printed, expected in cases.items():
            with self.subTest(printed=printed):
                self.assertEqual(self._with_classifier(printed), expected)

    def test_pull_request_cannot_supply_its_own_classifier(self) -> None:
        """The base's classifier decides, so an edited one changes nothing."""
        with tempfile.TemporaryDirectory() as tmp:
            repo = self._repo(tmp)
            base = self._commit(repo, "base", {"docs/guide.md": "base\n"})
            head = self._commit(repo, "topic", {
                "scripts/factory_ci_scope.py": "print('guards')\n",
                "native/roll-service/src/lib.rs": "x\n",
            })
            self.assertEqual(self._run_action(repo, "pull_request", base, head), "full")


if __name__ == "__main__":
    unittest.main()

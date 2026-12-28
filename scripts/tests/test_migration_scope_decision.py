"""Unit tests for migration_scope decision (issue #7623)."""

from __future__ import annotations

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))

import migration_scope  # noqa: E402


class DecideMigrationScopeTests(unittest.TestCase):
    """The migration-scope decision gates production DB contact."""

    def test_skip_when_no_migration_files_changed(self) -> None:
        """No migration diff means the deploy must not contact the DB."""
        scope = migration_scope.decide_migration_scope(
            live_revision="a" * 40,
            deploy_revision="b" * 40,
            changed_paths=["README.md", "frontend/src/App.tsx"],
        )
        self.assertFalse(scope.migrate)
        self.assertIn("database not contacted", scope.reason)

    def test_skip_when_live_equals_deploy(self) -> None:
        """An already-deployed SHA has no migrations to apply."""
        sha = "c" * 40
        scope = migration_scope.decide_migration_scope(
            live_revision=sha,
            deploy_revision=sha,
            changed_paths=None,
        )
        self.assertFalse(scope.migrate)
        self.assertIn("database not contacted", scope.reason)

    def test_migrate_when_migration_file_changed(self) -> None:
        """A changed migration file keeps the plan/up path enabled."""
        scope = migration_scope.decide_migration_scope(
            live_revision="a" * 40,
            deploy_revision="b" * 40,
            changed_paths=[
                "frontend/src/App.tsx",
                "native/migrate/migrations/U1776812345__add_foo.sql",
            ],
        )
        self.assertTrue(scope.migrate)
        self.assertIn("migration files changed", scope.reason)

    def test_fail_closed_when_live_revision_unknown(self) -> None:
        """Unknown live revision fails closed to the migration path."""
        scope = migration_scope.decide_migration_scope(
            live_revision=None,
            deploy_revision="b" * 40,
            changed_paths=["README.md"],
        )
        self.assertTrue(scope.migrate)
        self.assertIn("failing closed", scope.reason)

    def test_fail_closed_when_compare_inconclusive(self) -> None:
        """An inconclusive compare fails closed to the migration path."""
        scope = migration_scope.decide_migration_scope(
            live_revision="a" * 40,
            deploy_revision="b" * 40,
            changed_paths=None,
        )
        self.assertTrue(scope.migrate)
        self.assertIn("failing closed", scope.reason)

    def test_cli_emits_github_output_skip(self) -> None:
        """The CLI reports migrate=false when no DB contact is needed."""
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out.txt"
            out.write_text("", encoding="utf-8")
            env = {
                **dict(__import__("os").environ),
                "GITHUB_OUTPUT": str(out),
            }
            # same SHA => skip, no API call needed
            proc = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPTS / "migration_scope.py"),
                    "--repository",
                    "JoshCLWren/comic-pile",
                    "--deploy-sha",
                    "d" * 40,
                    "--live-sha",
                    "d" * 40,
                ],
                capture_output=True,
                text=True,
                env=env,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
            self.assertIn("migrate=false", out.read_text(encoding="utf-8"))
            self.assertIn("database not contacted", proc.stdout)

    def test_cli_emits_migrate_true_when_live_unknown(self) -> None:
        """The CLI fails closed when the live revision is unknown."""
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out.txt"
            out.write_text("", encoding="utf-8")
            env = {
                **dict(__import__("os").environ),
                "GITHUB_OUTPUT": str(out),
            }
            proc = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPTS / "migration_scope.py"),
                    "--repository",
                    "JoshCLWren/comic-pile",
                    "--deploy-sha",
                    "d" * 40,
                    "--live-sha",
                    "",
                ],
                capture_output=True,
                text=True,
                env=env,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
            self.assertIn("migrate=true", out.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()

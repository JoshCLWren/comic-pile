"""Behaviour of the Actions policy guard on fixture trees and fake API responses."""

from __future__ import annotations

import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "actions_policy_check.py"
spec = importlib.util.spec_from_file_location("actions_policy_check", SCRIPT)
assert spec is not None and spec.loader is not None
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

COVERED = ".github/workflows/covered.yml"
POLICY = {
    "name": "p",
    "enforcement": "active",
    "conditions": {"workflow_path": {"include": [COVERED], "exclude": []}},
    "rules": [
        {
            "type": "restrict_action_events",
            "parameters": {"allowed_events": ["pull_request_target", "push"]},
        }
    ],
}


class LintTest(unittest.TestCase):
    """Offline lint over temp workflow dirs."""

    def setUp(self) -> None:
        """Create a temp repo root with a policy and workflows dir."""
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / ".github/workflows").mkdir(parents=True)
        (self.root / ".github/actions-policies").mkdir(parents=True)
        self.write_policy(POLICY)

    def write_policy(self, policy: dict) -> None:
        """Write the policy file."""
        (self.root / check.POLICY_FILE).write_text(json.dumps(policy))

    def workflow(self, name: str, on_block: str) -> None:
        """Write a workflow with the given `on:` block."""
        (self.root / ".github/workflows" / name).write_text(
            f"name: x\n{on_block}\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps: []\n"
        )

    def test_covered_workflow_passes(self) -> None:
        """Covered pull_request_target workflow with allowed triggers passes."""
        self.workflow("covered.yml", "on:\n  pull_request_target:\n  push:\n")
        self.assertEqual(check.lint(self.root), [])

    def test_uncovered_pull_request_target_fails(self) -> None:
        """A new pull_request_target workflow outside the include list fails."""
        self.workflow("covered.yml", "on:\n  pull_request_target:\n")
        self.workflow("new.yml", "on: pull_request_target\n")
        problems = check.lint(self.root)
        self.assertEqual(len(problems), 1)
        self.assertIn("new.yml", problems[0])
        self.assertIn("not in the Actions policy", problems[0])

    def test_plain_pull_request_workflow_ignored(self) -> None:
        """Workflows without pull_request_target need no coverage."""
        self.workflow("covered.yml", "on: [pull_request_target, push]\n")
        self.workflow("other.yml", "on:\n  pull_request:\n  schedule:\n    - cron: '0 0 * * *'\n")
        self.assertEqual(check.lint(self.root), [])

    def test_disallowed_trigger_fails(self) -> None:
        """An included workflow using a trigger outside allowed_events fails."""
        self.workflow("covered.yml", "on:\n  pull_request_target:\n  issues:\n")
        problems = check.lint(self.root)
        self.assertEqual(len(problems), 1)
        self.assertIn("issues", problems[0])
        self.assertIn("allowed_events", problems[0])

    def test_unused_allowed_event_fails(self) -> None:
        """allowed_events no included workflow uses make the policy too loose."""
        self.workflow("covered.yml", "on:\n  pull_request_target:\n")
        problems = check.lint(self.root)
        self.assertEqual(len(problems), 1)
        self.assertIn("looser than needed", problems[0])
        self.assertIn("push", problems[0])

    def test_stale_include_missing_file_fails(self) -> None:
        """Include entry whose workflow file was deleted fails."""
        problems = check.lint(self.root)
        self.assertEqual(len(problems), 1)
        self.assertIn("no longer exists", problems[0])

    def test_stale_include_without_trigger_fails(self) -> None:
        """Include entry whose workflow dropped pull_request_target fails."""
        self.workflow("covered.yml", "on:\n  push:\n")
        problems = check.lint(self.root)
        self.assertEqual(len(problems), 1)
        self.assertIn("no longer uses pull_request_target", problems[0])


class DriftTest(unittest.TestCase):
    """Drift comparison against a fake API."""

    def fake(self, live: dict | None):
        """Build a requester serving one live policy (or none)."""
        calls: list[tuple[str, str, object]] = []

        def requester(method: str, endpoint: str, body: object) -> dict:
            calls.append((method, endpoint, body))
            if method == "GET" and "/actions/policies?" in endpoint:
                return {"policies": [] if live is None else [{"id": 7, "name": "p"}]}
            if method == "GET":
                return {"id": 7, **(live or {})}
            return {"id": 7, "echo": body}

        return requester, calls

    def test_matching_policy_has_no_drift_despite_ordering(self) -> None:
        """Reordered include/allowed_events lists and extra metadata are not drift."""
        live = json.loads(json.dumps(POLICY))
        live["rules"][0]["parameters"]["allowed_events"].reverse()
        live["updated_at"] = "now"
        requester, _ = self.fake(live)
        self.assertEqual(check.drift(requester, "o/r", check.POLICY_FILE, POLICY), [])

    def test_changed_rules_reports_drift_and_fix_command(self) -> None:
        """A live policy with fewer events is drift and prints the PUT command."""
        live = json.loads(json.dumps(POLICY))
        live["rules"][0]["parameters"]["allowed_events"] = ["push"]
        requester, _ = self.fake(live)
        problems = check.drift(requester, "o/r", check.POLICY_FILE, POLICY)
        self.assertTrue(any(p.startswith("rules differs") for p in problems))
        self.assertIn("-X PUT", problems[-1])
        self.assertIn("repos/o/r/actions/policies/7", problems[-1])

    def test_changed_enforcement_is_drift(self) -> None:
        """Enforcement mode changes are drift."""
        live = {**POLICY, "enforcement": "disabled"}
        requester, _ = self.fake(live)
        problems = check.drift(requester, "o/r", check.POLICY_FILE, POLICY)
        self.assertTrue(any(p.startswith("enforcement differs") for p in problems))

    def test_missing_policy_is_drift(self) -> None:
        """No live policy by that name is drift, with a POST command."""
        requester, _ = self.fake(None)
        problems = check.drift(requester, "o/r", check.POLICY_FILE, POLICY)
        self.assertIn("missing", problems[0])
        self.assertIn("-X POST", problems[0])

    def test_apply_creates_or_updates(self) -> None:
        """Apply POSTs when missing and PUTs when present."""
        requester, calls = self.fake(None)
        check.apply(requester, "o/r", POLICY)
        self.assertEqual(calls[-1][0], "POST")
        requester, calls = self.fake(POLICY)
        check.apply(requester, "o/r", POLICY)
        self.assertEqual(calls[-1][:2], ("PUT", "repos/o/r/actions/policies/7"))


class PaginationAndApplyGuardTest(unittest.TestCase):
    """Pagination and duplicate-policy guard."""

    def test_find_live_follows_pages(self) -> None:
        """A policy on the second page is still found."""
        full = check.PAGE_SIZE
        pages = {
            1: [{"id": i, "name": f"other{i}"} for i in range(full)],
            2: [{"id": 999, "name": "p"}],
        }

        def requester(method: str, endpoint: str, body: object) -> dict:
            if endpoint.endswith("/actions/policies/999"):
                return {"id": 999, **POLICY}
            page = int(endpoint.rsplit("page=", 1)[1])
            return {"policies": pages.get(page, [])}

        live = check.find_live(requester, "o/r", "p")
        self.assertIsNotNone(live)
        self.assertEqual(live["id"], 999)

    def test_apply_refuses_renamed_duplicate(self) -> None:
        """A single differently named policy covering the same workflows blocks POST."""
        calls: list[str] = []
        other = {**POLICY, "name": "old name", "id": 5}

        def requester(method: str, endpoint: str, body: object) -> dict:
            calls.append(method)
            if endpoint.endswith("/actions/policies/5"):
                return other
            return {"policies": [{"id": 5, "name": "old name"}]}

        with self.assertRaises(SystemExit) as ctx:
            check.apply(requester, "o/r", POLICY)
        self.assertIn("old name", str(ctx.exception))
        self.assertNotIn("POST", calls)

    def test_apply_creates_when_other_policy_unrelated(self) -> None:
        """A differently named policy covering other workflows does not block POST."""
        calls: list[str] = []
        other = json.loads(json.dumps(POLICY))
        other.update(name="unrelated", id=5)
        other["conditions"]["workflow_path"]["include"] = [".github/workflows/z.yml"]

        def requester(method: str, endpoint: str, body: object) -> dict:
            calls.append(method)
            if endpoint.endswith("/actions/policies/5"):
                return other
            return {"policies": [{"id": 5, "name": "unrelated"}]}

        check.apply(requester, "o/r", POLICY)
        self.assertEqual(calls[-1], "POST")


class RealRepoTest(unittest.TestCase):
    """The committed repo state must satisfy its own policy."""

    def test_repo_workflows_covered(self) -> None:
        """Lint passes on the real workflows."""
        self.assertEqual(check.lint(check.ROOT), [])


if __name__ == "__main__":
    unittest.main()

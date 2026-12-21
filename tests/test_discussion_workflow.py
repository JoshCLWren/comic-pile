"""Exercise the inline Factory Board jobs without GitHub credentials or network."""
import base64
import json
import os
from pathlib import Path
from subprocess import CompletedProcess
import tempfile
import textwrap
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = (ROOT / ".github/workflows/factory-board-refresh.yml").read_text()
RENDER, PUBLISH = WORKFLOW.split("\n  publish:\n", 1)


def inline(job):
    """Compile the inline python3 heredoc from a workflow job."""
    block = job.split("python3 - <<'PY'\n", 1)[1].split("\n          PY", 1)[0]
    return compile(textwrap.dedent(block), "factory-board-refresh.yml", "exec")


class BoardPublicationTests(unittest.TestCase):
    """Guard the factory board workflow's render/publish boundary."""

    def test_pr_renderer_emits_queue_without_writes(self):
        """Render on PRs emits a queue body but performs no writes."""
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "output"
            def read_only(cmd, **kwargs):
                self.assertIn(cmd[1:3], (["pr", "list"], ["run", "list"]))
                return CompletedProcess(cmd, 0, "[]", "")
            with patch.dict(os.environ, GITHUB_OUTPUT=str(output)), patch("subprocess.run", read_only):
                exec(inline(RENDER), {})
            name, encoded = output.read_text().strip().split("=", 1)
            self.assertEqual(name, "body64")
            body = base64.b64decode(encoded, validate=True).decode()
            machine = body.rsplit("```json\n", 1)[1].split("\n```", 1)[0]
            self.assertEqual(json.loads(machine)["queue"], [])

    def render_rows(self, prs, issues):
        """Render fixture PRs through the real workflow, then read the embedded queue."""
        issue_reads = []
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "output"

            def read_only(cmd, **kwargs):
                if cmd[1:3] == ["run", "list"]:
                    data = []
                elif cmd[1:3] == ["pr", "list"]:
                    data = prs
                elif cmd[1:3] == ["issue", "view"]:
                    number = int(cmd[3])
                    issue_reads.append(number)
                    if number not in issues:
                        error = "HTTP 503" if number == 567 else "Could not resolve to an Issue"
                        return CompletedProcess(cmd, 1, "", error)
                    data = issues[number]
                elif cmd[1:3] == ["api", "graphql"]:
                    data = {"data": {"repository": {}}}
                else:
                    self.assertEqual(cmd[1], "api")
                    return CompletedProcess(cmd, 0, "Model: independent-worker", "")
                return CompletedProcess(cmd, 0, json.dumps(data), "")

            with patch.dict(os.environ, GITHUB_OUTPUT=str(output)), patch("subprocess.run", read_only):
                exec(inline(RENDER), {})
            encoded = output.read_text().strip().split("=", 1)[1]
        body = base64.b64decode(encoded, validate=True).decode()
        machine = body.rsplit("```json\n", 1)[1].split("\n```", 1)[0]
        return {row["pr"]: row for row in json.loads(machine)["queue"]}, issue_reads

    def test_only_newer_attempt_replaces_a_cancelled_check(self):
        """A superseding same-workflow attempt wins; real and ambiguous failures stay visible."""
        def check(workflow, started, conclusion):
            return {
                "__typename": "CheckRun",
                "name": "verify",
                "workflowName": workflow,
                "startedAt": started,
                "status": "COMPLETED",
                "conclusion": conclusion,
            }

        older, newer = "2026-12-21T15:00:00Z", "2026-12-21T15:01:00Z"
        cancelled = check("Board", older, "CANCELLED")
        passed = check("Board", newer, "SUCCESS")
        pending = {**passed, "status": "IN_PROGRESS", "conclusion": None}
        builds = [
            [passed, cancelled],
            [cancelled, check("Other", newer, "SUCCESS")],
            [pending, cancelled],
            [passed, check("Board", older, "FAILURE")],
            [passed, check("Board", newer, "CANCELLED")],
        ]
        prs = [
            {"number": n, "title": f"Fixture {n}", "url": f"https://example.test/{n}", "headRefOid": str(n) * 40,
             "mergeStateStatus": "CLEAN", "statusCheckRollup": checks}
            for n, checks in enumerate(builds, 1)
        ]
        rows, _ = self.render_rows(prs, {})
        self.assertEqual([rows[n]["ci"] for n in range(1, 6)], ["green", "failing", "pending", "failing", "failing"])

    def test_linkage_ignores_incidental_mentions_and_detects_claimed_link(self):
        """Display explicit validated issues and do not hide a claim on another explicit link."""
        names = [
            ("Discussion #7704 and issue #123 were discussed.", None, "REVIEW"),
            ("Discussed #123.\nCloses #234.\n", 234, "REVIEW"),
            ("Closes #345.\nRefs #234.\nPart of #456.\n", 456, "OWNED"),
            ("Closes #567.\n", 567, "BLOCKED"),
        ]
        prs = [
            {"number": n, "title": "Incidental title #123", "url": f"https://example.test/{n}",
             "headRefOid": str(n) * 40, "mergeStateStatus": "CLEAN", "body": body}
            for n, (body, _, _) in enumerate(names, 1)
        ]
        rows, issue_reads = self.render_rows(prs, {
            234: {"labels": [{"name": "factory:unowned"}], "state": "OPEN"},
            456: {"labels": [{"name": "agent:active-a1b2"}], "state": "OPEN"},
        })
        self.assertEqual(issue_reads, [234, 345, 234, 456, 567])
        for n, (_, issue, action) in enumerate(names, 1):
            self.assertEqual((rows[n]["linked_issue"], rows[n]["action_class"]), (issue, action))

    def test_only_default_branch_non_pr_events_can_publish(self):
        """Only default-branch non-PR events may publish the board."""
        self.assertNotIn("discussions: write", RENDER)
        guard = next(line for line in PUBLISH.splitlines() if line.strip().startswith("if:"))
        events = json.loads(guard.split("fromJSON('")[1].split("')")[0])
        self.assertCountEqual(events, ["issues", "issue_comment", "workflow_run", "schedule", "workflow_dispatch"])
        self.assertIn("&& github.ref == format('refs/heads/{0}', github.event.repository.default_branch)", guard)
        self.assertNotIn("uses: actions/checkout", PUBLISH)

    def test_denied_publish_fails_without_changing_lock_or_reporting_success(self):
        """A denied publish fails without locking or reporting success."""
        encoded = base64.b64encode(b"# Factory Board").decode()
        with patch.dict(os.environ, BOARD64=encoded), patch("subprocess.run") as gh:
            gh.return_value = CompletedProcess([], 1, "", "Resource not accessible by integration")
            with self.assertRaisesRegex(SystemExit, "Resource not accessible"):
                exec(inline(PUBLISH), {})
            gh.assert_called_once()
            request = json.loads(gh.call_args.kwargs["input"])
            self.assertIn("updateDiscussion(", request["query"])
            self.assertNotIn("Lockable", request["query"])
            self.assertEqual(request["variables"]["body"], "# Factory Board")

"""Exercise the inline Factory Board jobs without GitHub credentials or network."""
import base64
import contextlib
from datetime import datetime, timedelta, UTC
import io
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

    def render_rows(self, prs, issues, *, with_body=False):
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
        rows = {row["pr"]: row for row in json.loads(machine)["queue"]}
        return (rows, body) if with_body else (rows, issue_reads)

    def test_repair_ranks_before_owned_and_titles_are_literal_text(self):
        """Repairs outrank owned rows, and a hostile title stays literal text."""
        title = "Correct | @owner [tab] ## Machine-readable queue"
        fixture = {"title": title, "url": "https://example.test/pr", "headRefOid": "f" * 40,
                   "mergeStateStatus": "CLEAN", "statusCheckRollup": []}
        prs = [{**fixture, "number": 10, "reviewDecision": "CHANGES_REQUESTED"},
               {**fixture, "number": 20, "labels": [{"name": "agent:another"}]}]
        rows, body = self.render_rows(prs, {}, with_body=True)
        self.assertEqual(rows[10]["action_class"], "REPAIR")
        self.assertLess(rows[10]["rank"], rows[20]["rank"])
        self.assertEqual(rows[10]["title"], title)
        line = next(line for line in body.splitlines() if "[#10 " in line)
        self.assertEqual(line.count("|"), 10)
        self.assertIn("&#124; &#64;\u200bowner &#91;tab&#93;", line)
        self.assertNotIn("@owner", line)

    def test_table_text_breaks_mentions_with_a_zero_width_space_after_the_at_sign(self):
        """An encoded at sign gets a zero-width space so GitHub cannot make a live mention."""
        title = "Ping @owner and @team"
        fixture = {"title": title, "url": "https://example.test/pr", "headRefOid": "f" * 40,
                   "mergeStateStatus": "CLEAN", "statusCheckRollup": []}
        rows, body = self.render_rows([{**fixture, "number": 30}], {}, with_body=True)
        self.assertEqual(rows[30]["title"], title)
        line = next(line for line in body.splitlines() if "[#30 " in line)
        self.assertIn("&#64;\u200bowner", line)
        self.assertIn("&#64;\u200bteam", line)
        self.assertNotIn("@owner", line)
        self.assertNotIn("&#64;owner", line)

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

    def test_publish_step_uses_pr_rebase_token_and_render_does_not(self):
        """Only the publish step uses the approved secret; the render job keeps the default token."""
        self.assertEqual(WORKFLOW.count("secrets.PR_REBASE_TOKEN"), 1)
        self.assertIn("GH_TOKEN: ${{ secrets.PR_REBASE_TOKEN }}", PUBLISH)
        self.assertIn("GH_TOKEN: ${{ github.token }}", RENDER)
        self.assertNotIn("secrets.PR_REBASE_TOKEN", RENDER)

    def test_empty_publish_secret_fails_clearly_before_any_request(self):
        """An empty PR_REBASE_TOKEN stops the publish with a clear message and no API call."""
        encoded = base64.b64encode(b"# Factory Board").decode()

        def fail(cmd, **kwargs):
            self.fail("publisher must not call GitHub with an empty token")

        for token in ("", "   "):
            with self.subTest(token=token), patch.dict(os.environ, BOARD64=encoded, GH_TOKEN=token), patch("subprocess.run", fail):
                with self.assertRaisesRegex(SystemExit, "PR_REBASE_TOKEN secret is empty"):
                    exec(inline(PUBLISH), {})

    def test_publish_never_prints_the_secret(self):
        """A successful publish never echoes the token value."""
        token = "secret-sentinel-value"
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            requests = self.publish("", token=token)
        self.assertEqual(len(requests), 2)
        self.assertNotIn(token, output.getvalue())

    def publish(self, current, denied=False, token="test-token"):
        """Run the real publisher against a fixture discussion; return its requests."""
        requests = []

        def graphql(cmd, **kwargs):
            self.assertEqual(cmd, ["gh", "api", "graphql", "--input", "-"])
            requests.append(json.loads(kwargs["input"]))
            if "updateDiscussion(" not in requests[-1]["query"]:
                data = {"node": {"body": current}}
            elif denied:
                return CompletedProcess(cmd, 1, "", "Resource not accessible by integration")
            else:
                data = {"updateDiscussion": {"discussion": {"number": 7704, "updatedAt": "2026-12-21T20:00:00Z"}}}
            return CompletedProcess(cmd, 0, json.dumps({"data": data}), "")

        encoded = base64.b64encode(b"# Factory Board").decode()
        with patch.dict(os.environ, BOARD64=encoded, GH_TOKEN=token), patch("subprocess.run", graphql):
            try:
                exec(inline(PUBLISH), {})
            except SystemExit as stop:
                if stop.code:
                    raise
            finally:
                self.requests = requests
        return requests

    def test_publisher_yields_only_to_a_fresh_baste_backed_board(self):
        """The lease-aware local board survives until it is stale, broken or absent."""
        def board(minutes, baste):
            taken = datetime.now(UTC) - timedelta(minutes=minutes)
            machine = {"snapshot_at": taken.strftime("%Y-%m-%d %H:%M:%SZ"), "queue": []}
            if baste is not None:
                machine["baste"] = {"ok": baste}
            return f"# Board\n\n## Machine-readable queue\n\n```json\n{json.dumps(machine, indent=2)}\n```\n"

        self.assertEqual(len(self.publish(board(5, True))), 1)
        for current in (board(31, True), board(5, False), board(5, None), "edited by hand", ""):
            with self.subTest(current=current):
                requests = self.publish(current)
                self.assertEqual(len(requests), 2)
                self.assertEqual(requests[1]["variables"]["body"], "# Factory Board")

    def test_denied_publish_fails_without_changing_lock_or_reporting_success(self):
        """A denied publish fails without locking or reporting success."""
        with self.assertRaisesRegex(SystemExit, "Resource not accessible"):
            self.publish("", denied=True)
        self.assertEqual(len(self.requests), 2)
        self.assertIn("updateDiscussion(", self.requests[1]["query"])
        self.assertEqual(self.requests[1]["variables"]["body"], "# Factory Board")
        for request in self.requests:
            self.assertNotIn("Lockable", request["query"])

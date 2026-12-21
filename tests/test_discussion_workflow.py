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

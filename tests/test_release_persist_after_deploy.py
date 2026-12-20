"""Slow-deploy simulation for the Release writer (#7436).

One merged PR travels through the real decision, selection, reuse and deploy
gate functions. Production, GitHub and the release ledger are in-memory
fakes. The ledger fake keeps the two unique source keys of ``releases``
(``uq_release_source_pr`` and ``uq_release_source_merge_sha``) and answers a
repeat like the trusted publisher does (``already_present``).
"""

from __future__ import annotations

import json
from datetime import UTC, datetime, timedelta
from pathlib import Path

import pytest

from scripts import deployed_revision as revisions
from scripts import release_candidate_reuse as reuse
from scripts import release_deploy_wait as wait
from scripts import release_recovery as recovery

REPO = "acme/widgets"
API = "https://api.github.com/repos/acme/widgets"
PR = 7436
OLD_SHA = "1" * 40
MERGE_SHA = "2" * 40
HISTORY = [OLD_SHA, MERGE_SHA]
MERGE_RUN_ID = 1001
DISPATCH_RUN_ID = 2002


def _ancestor(target: str, revision: str) -> bool:
    return HISTORY.index(target) <= HISTORY.index(revision)


class LaggingProduction:
    """Production that serves the old revision until the deploy finishes."""

    def __init__(self) -> None:
        """Start on the revision that production served before the merge."""
        self.revision = OLD_SHA

    def deploy(self, revision: str) -> None:
        """Finish a deploy of the given revision."""
        self.revision = revision

    def verdict(self, target: str | None) -> revisions.DeployedRevisionVerdict:
        """Return the verdict that the persist gate reads."""
        return revisions.deployed_revision_verdict(
            target,
            alias_revision=self.revision,
            content_revision=self.revision,
            is_ancestor=_ancestor,
        )


class Ledger:
    """In-memory ``releases`` table with both source-identity unique keys."""

    def __init__(self) -> None:
        """Start with an empty table."""
        self.rows: list[tuple[str, int, str]] = []

    def lookup(self, repository: str, numbers: list[int], shas: list[str]) -> list:
        """Return the rows that match any number or SHA, as recovery reads them."""
        return [
            (number, sha)
            for repo, number, sha in self.rows
            if repo == repository and (number in numbers or sha in shas)
        ]

    def publish(self, record: dict) -> str:
        """Insert a record once, as the trusted publisher does."""
        key = (record["source_repository"], record["source_pr_number"], record["source_merge_sha"])
        clash = [
            row for row in self.rows if row[0] == key[0] and (row[1] == key[1] or row[2] == key[2])
        ]
        if clash:
            assert clash == [key], "provenance conflict"
            return "already_present"
        self.rows.append(key)
        return "inserted"


class GitHub:
    """Pulls, artifacts and runs as the REST API returns them."""

    def __init__(self) -> None:
        """Start with one merged pull request and no artifacts."""
        merged = (datetime.now(UTC) - timedelta(minutes=10)).isoformat().replace("+00:00", "Z")
        self.pull = {
            "number": PR,
            "merged_at": merged,
            "updated_at": merged,
            "merge_commit_sha": MERGE_SHA,
            "title": "Reader change",
            "base": {"ref": "main"},
        }
        self.artifacts: list[dict] = []
        self.runs: dict[int, dict] = {}

    def upload(self, run_id: int, event: str) -> None:
        """Store a candidate artifact for a run."""
        self.runs[run_id] = {"path": reuse.WORKFLOW_PATH, "event": event}
        self.artifacts.append(
            {
                "name": reuse.artifact_name(PR),
                "expired": False,
                "created_at": "2026-12-20T08:00:00Z",
                "workflow_run": {"id": run_id},
            }
        )

    def __call__(self, url: str) -> object:
        """Answer a REST request for the fake repository."""
        if url.startswith(f"{API}/pulls?"):
            return [self.pull]
        if url == f"{API}/pulls/{PR}":
            return self.pull
        if url.startswith(f"{API}/actions/artifacts?"):
            return {"artifacts": self.artifacts}
        if url.startswith(f"{API}/actions/runs/"):
            return self.runs[int(url.rsplit("/", 1)[1])]
        raise AssertionError(url)


class Writer:
    """The Release writer jobs, wired to the real script functions."""

    def __init__(self, tmp_path: Path) -> None:
        """Wire production, GitHub and the ledger together."""
        self.production = LaggingProduction()
        self.ledger = Ledger()
        self.github = GitHub()
        self.tmp = tmp_path
        self.model_calls = 0
        self.dispatched: list[int] = []

    def _generate(self, run_id: int, event: str) -> Path:
        stage = self.tmp / f"run-{run_id}" / "candidate.json"
        reused = False
        if event == "workflow_dispatch":
            source_run = reuse.find_merge_time_run(
                REPO, PR, current_run_id=str(run_id), request_json=self.github
            )
            if source_run is not None:
                download = self.tmp / f"artifact-{source_run}"
                reused = reuse.adopt_candidate(
                    download, stage, repository=REPO, pr_number=PR, request_json=self.github
                )
        if not reused:
            self.model_calls += 1
            stage.parent.mkdir(parents=True, exist_ok=True)
            record = {
                "source_repository": REPO,
                "source_pr_number": PR,
                "source_merge_sha": MERGE_SHA,
                "title": "Reader change",
            }
            stage.write_text(json.dumps(record), encoding="utf-8")
        artifact = self.tmp / f"artifact-{run_id}"
        artifact.mkdir(parents=True, exist_ok=True)
        (artifact / reuse.CANDIDATE_FILE).write_text(stage.read_text(encoding="utf-8"))
        self.github.upload(run_id, event)
        return stage

    def merge_run(self) -> str:
        """Run the merge-time job and return its result."""
        stage = self._generate(MERGE_RUN_ID, "pull_request_target")
        result = wait.decide_for_pr(
            REPO, PR, request_json=self.github, fetch_verdict=self.production.verdict
        )
        if result["deployed"] != "true":
            return "waited"
        return self._persist(stage)

    def recover(self) -> bool:
        """Run the recovery job and return True when it dispatches a run."""
        summary = recovery.select_sources(
            REPO,
            request_json=self.github,
            fetch_verdict=self.production.verdict,
            is_ancestor=_ancestor,
            lookup=self.ledger.lookup,
        )
        if summary["needed"]:
            self.dispatched.append(int(summary["pr_number"]))
        return bool(summary["needed"])

    def dispatched_run(self) -> str:
        """Run the recovery-dispatched job and return its ledger result."""
        stage = self._generate(DISPATCH_RUN_ID, "workflow_dispatch")
        return self._persist(stage)

    def _persist(self, stage: Path) -> str:
        recovery.verify_deployed(
            MERGE_SHA, fetch_verdict=self.production.verdict, is_ancestor=_ancestor
        )
        return self.ledger.publish(json.loads(stage.read_text(encoding="utf-8")))


def test_slow_deploy_publishes_once_after_production_catches_up(tmp_path: Path) -> None:
    """Merge, wait for the deploy, then publish one record with one model call."""
    writer = Writer(tmp_path)

    # Merge lands while production still serves the old revision.
    assert writer.merge_run() == "waited"
    assert writer.ledger.rows == []
    # Recovery before the deploy finds nothing publishable.
    assert writer.recover() is False

    # The deploy finishes; Deploy Production completion starts recovery.
    writer.production.deploy(MERGE_SHA)
    assert writer.recover() is True
    assert writer.dispatched == [PR]
    assert writer.dispatched_run() == "inserted"

    # One model call in total: the dispatched run reused the merge-time candidate.
    assert writer.model_calls == 1
    assert writer.ledger.rows == [(REPO, PR, MERGE_SHA)]


def test_sweep_and_reruns_do_not_add_a_second_record(tmp_path: Path) -> None:
    """A later sweep and a rerun leave one record in the ledger."""
    writer = Writer(tmp_path)
    writer.merge_run()
    writer.production.deploy(MERGE_SHA)
    writer.recover()
    writer.dispatched_run()

    # A scheduled sweep runs the same selection and finds nothing missing.
    assert writer.recover() is False
    # A rerun of the dispatched run is a no-op at the ledger.
    assert writer.dispatched_run() == "already_present"
    assert writer.ledger.rows == [(REPO, PR, MERGE_SHA)]


def test_sweep_publishes_when_the_deploy_event_was_missed(tmp_path: Path) -> None:
    """The sweep publishes when no deploy event reached the writer."""
    writer = Writer(tmp_path)
    writer.merge_run()
    # Production catches up, but no Deploy Production event reaches the writer.
    writer.production.deploy(MERGE_SHA)
    # The scheduled sweep uses the same bounded selection.
    assert writer.recover() is True
    assert writer.dispatched_run() == "inserted"
    assert writer.ledger.rows == [(REPO, PR, MERGE_SHA)]


def test_fast_deploy_publishes_at_merge_time(tmp_path: Path) -> None:
    """A deploy that is already done lets the merge run publish."""
    writer = Writer(tmp_path)
    writer.production.deploy(MERGE_SHA)
    assert writer.merge_run() == "inserted"
    assert writer.recover() is False
    assert writer.model_calls == 1


def test_publish_gate_refuses_an_undeployed_merge(tmp_path: Path) -> None:
    """The #4810 gate: no persist while production lacks the merge."""
    writer = Writer(tmp_path)
    stage = writer._generate(DISPATCH_RUN_ID, "workflow_dispatch")
    with pytest.raises(recovery.RecoveryError, match="not contained"):
        writer._persist(stage)
    assert writer.ledger.rows == []

"""Concurrency policy for adopter and application workflows.

Maintenance workflows (reconcilers, projections, wakes, PR test lanes) must
coalesce superseded runs, while durable writers stay scoped per target and are
never cancelled in progress. These assertions pin the policy so a later caller
sync or workflow edit cannot silently restore redundant queuing.
"""

from __future__ import annotations

from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github" / "workflows"


def _workflow(name: str) -> dict:
    return yaml.safe_load((WORKFLOWS / name).read_text(encoding="utf-8"))


@pytest.mark.parametrize(
    "name",
    ["native-vercel-rust.yml", "docs.yml", "factory-cli-contract.yml"],
)
def test_pr_test_lanes_cancel_superseded_heads(name: str) -> None:
    """A newer push to a PR supersedes its older test run; main runs stay."""
    concurrency = _workflow(name)["concurrency"]
    assert (
        "${{ github.event.pull_request.number || github.ref }}"
        in concurrency["group"]
    )
    assert concurrency["cancel-in-progress"] == "${{ github.event_name == 'pull_request' }}"


def test_status_pages_bounds_pending_refreshes_without_cancelling_deploys() -> None:
    """Status refreshes collapse, but an in-flight Pages deployment is kept."""
    concurrency = _workflow("factory-status-pages.yml")["concurrency"]
    assert concurrency["queue"] == "single"
    assert concurrency["cancel-in-progress"] is False


def test_reconciler_cancels_sweeps_but_keeps_durable_routing_runs() -> None:
    """The idempotent sweep supersedes; Greptile routing ingests a cooldown."""
    concurrency = _workflow("factory-issue-pr-state-reconciler.yml")["concurrency"]
    cancel = concurrency["cancel-in-progress"]
    assert isinstance(cancel, str) and cancel.startswith("${{ !(")
    assert "pull_request_review" in cancel
    assert "issue_comment" in cancel


def test_release_writer_scopes_durable_publication_to_the_exact_pr() -> None:
    """Merged-event and dispatched publication of one PR cannot overlap."""
    concurrency = _workflow("release-writer.yml")["concurrency"]
    assert concurrency["group"].startswith(
        "release-writer-${{ github.event.pull_request.number || inputs.pr_number"
    )
    assert concurrency["cancel-in-progress"] is False


def test_deploy_cron_is_a_backstop_not_a_five_minute_poller() -> None:
    """Push, drain and wakeup dispatch deploys; the schedule only recovers."""
    workflow = _workflow("deploy-production.yml")
    triggers = workflow[True] if True in workflow else workflow["on"]
    assert [entry["cron"] for entry in triggers["schedule"]] == ["*/15 * * * *"]


@pytest.mark.parametrize(
    "name",
    ["rust-first-head-quality.yml", "opencode-go-inference-probe.yml"],
)
def test_read_only_reports_cancel_overlapping_runs(name: str) -> None:
    """Diagnostic and report runs have no writes, so overlap adds nothing."""
    concurrency = _workflow(name)["concurrency"]
    assert concurrency["cancel-in-progress"] is True

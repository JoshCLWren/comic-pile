"""Concurrency policy for adopter and application workflows.

Maintenance workflows (reconcilers, projections, wakes, PR test lanes) need an
explicit, bounded concurrency policy: idempotent read-only work collapses, while
durable writers stay scoped per target and are never cancelled in progress.
These assertions pin the policy so a later caller sync or workflow edit cannot
silently restore redundant queuing or cancel a durable write.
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
    ["docs.yml", "factory-cli-contract.yml"],
)
def test_pr_test_lanes_cancel_superseded_heads(name: str) -> None:
    """A newer push to a PR supersedes its older test run; main runs stay."""
    concurrency = _workflow(name)["concurrency"]
    assert (
        "${{ github.event.pull_request.number || github.ref }}"
        in concurrency["group"]
    )
    assert concurrency["cancel-in-progress"] == "${{ github.event_name == 'pull_request' }}"


def test_ci_cancels_superseded_pr_and_main_heads_per_ref() -> None:
    """CI cancels stale PR heads and older main runs; other refs keep runs.

    This is the rotisserie adopter contract for the CI workflow: the group
    keys on the workflow plus PR number (falling back to ref), and
    cancellation applies to pull_request events and to main-ref runs, so a
    newer main commit supersedes an older main run instead of queueing
    behind it. Deploy/release workflows are separate and never cancel.
    """
    concurrency = _workflow("ci.yml")["concurrency"]
    assert concurrency["group"] == (
        "ci-${{ github.workflow }}-"
        "${{ github.event.pull_request.number || github.ref }}"
    )
    assert concurrency["cancel-in-progress"] == (
        "${{ github.event_name == 'pull_request' "
        "|| github.ref == 'refs/heads/main' }}"
    )


def test_deploy_production_never_cancels_an_in_flight_deploy() -> None:
    """Deploy Production stays queued, never cancelled by a newer merge.

    The durable release-writer pin below covers the publication lane; this
    pins the deploy lane so a later workflow edit cannot silently make a
    new merge cancel an in-flight production deploy.
    """
    deploy = _workflow("deploy-production.yml")["concurrency"]
    assert deploy["cancel-in-progress"] is False


def test_status_pages_retains_queued_deploys_without_cancelling() -> None:
    """A queued push refresh keeps its Pages deployment; running deploys stay."""
    concurrency = _workflow("factory-status-pages.yml")["concurrency"]
    assert concurrency["queue"] == "max"
    assert concurrency["cancel-in-progress"] is False


def test_reconciler_never_cancels_durable_issue_writes() -> None:
    """Label writes and Greptile cooldown ingests are durable, so runs never cancel."""
    concurrency = _workflow("factory-issue-pr-state-reconciler.yml")["concurrency"]
    assert concurrency["cancel-in-progress"] is False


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

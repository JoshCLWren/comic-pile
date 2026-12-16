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
    assert "${{ github.event.pull_request.number || github.ref }}" in concurrency["group"]
    assert concurrency["cancel-in-progress"] == "${{ github.event_name == 'pull_request' }}"


def test_ci_caps_pr_runs_in_five_buckets_and_never_cancels() -> None:
    """CI caps full PR runs at five buckets and never cancels a running head.

    #7194 replaced the old per-ref cancellation (PR-number/ref group, cancel
    on PR and main events) with five round-robin PR buckets derived from the
    last digit of run_number - the measured queueing knee. Superseded-head
    handling survives for queued runs (one pending per bucket, newer replaces
    older); running heads and main/push/dispatch runs are never cancelled.
    Deploy/release workflows stay separate.
    """
    concurrency = _workflow("ci.yml")["concurrency"]
    assert concurrency["cancel-in-progress"] is False
    group = str(concurrency["group"])
    assert "github.event_name == 'pull_request'" in group
    assert "pr-bucket-" in group and "-ref-" in group
    assert "github.event.pull_request.number" not in group
    assert "github.run_number" in group and "github.ref" in group
    assert group.count("endsWith(github.run_number,") == 10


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


def test_deploy_production_has_no_rejected_login_smoke() -> None:
    """Production deploy must not submit synthetic invalid credentials (#7116).

    Rejected-login behavior stays covered by the native auth HTTP tests
    (`native/roll-service/tests/auth_http.rs`); the health and unknown-route
    smokes still prove the Rust runtime and revision in production.
    """
    text = (WORKFLOWS / "deploy-production.yml").read_text(encoding="utf-8")
    steps = _workflow("deploy-production.yml")["jobs"]["deploy"]["steps"]
    names = [step.get("name", "") for step in steps]
    assert "Smoke production Rust health" in names
    assert "Smoke production unknown API returns native Rust 404" in names
    assert not any("rejected login" in name.lower() for name in names)
    assert "/api/v2/auth/login" not in text
    assert "auth_smoke" not in text


def test_native_vercel_rust_duplicate_workflow_is_gone() -> None:
    """rust-roll via CI Summary already proved the exact head before merge.

    The native-vercel-rust test job re-ran lockfile/fmt/check/test on every
    main push after #7078 removed its pull_request trigger, duplicating the
    required CI Summary run on the same commit, and nothing consumed its
    outputs (no needs, artifacts, workflow_run, or required status check —
    the ruleset requires only CI Summary). The deploy-fix cross-build that
    used to live beside it keeps its exact label gate in rust-roll.yml, and
    production deploys keep their own push trigger.
    """
    assert not (WORKFLOWS / "native-vercel-rust.yml").exists()
    cross = _workflow("rust-roll.yml")["jobs"]["production-cross-build"]
    assert cross["if"] == (
        "github.event_name == 'pull_request' "
        "&& contains(github.event.pull_request.labels.*.name, 'deploy-fix')"
    )
    deploy = _workflow("deploy-production.yml")
    triggers = deploy[True] if True in deploy else deploy["on"]
    assert triggers["push"]["branches"] == ["main"]


@pytest.mark.parametrize(
    "name",
    ["rust-first-head-quality.yml", "opencode-go-inference-probe.yml"],
)
def test_read_only_reports_cancel_overlapping_runs(name: str) -> None:
    """Diagnostic and report runs have no writes, so overlap adds nothing."""
    concurrency = _workflow(name)["concurrency"]
    assert concurrency["cancel-in-progress"] is True

"""Regression tests for issue #5752: release-writer queue and factory merge trigger.

Covers Greptile PR #3993 findings:
1. Factory releases never start - factory merges with GITHUB_TOKEN do not emit
   pull_request_target, so release-writer must be triggered explicitly. The
   per-PR dispatch fan-out on merge-drain/dispatcher completion was later
   deleted: it dispatched generations before deployment landed and they
   failed the deployed-before-publish gate. Deploy-driven recovery (the
   oldest missing deployed source) is the sole workflow_run path.
2. Pending releases get dropped - a shared concurrency group with one pending
   slot drops queued PRs when more merges arrive.
"""
from __future__ import annotations

from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS_DIR = ROOT / ".github" / "workflows"
RELEASE_WRITER_WORKFLOW = WORKFLOWS_DIR / "release-writer.yml"


def _release_writer() -> dict:
    return yaml.safe_load(RELEASE_WRITER_WORKFLOW.read_text(encoding="utf-8"))


def test_release_writer_uses_per_pr_concurrency_group() -> None:
    """Finding 2: different merged PRs must not replace each other's pending run."""
    workflow = _release_writer()
    concurrency = workflow["concurrency"]
    assert concurrency["cancel-in-progress"] is False
    group = str(concurrency["group"])
    assert "pull_request.number" in group or "inputs.pr_number" in group
    # A static single queue drops pending PRs when a third merge arrives.
    assert group != "release-writer"


def test_release_writer_does_not_trigger_on_merge_drain_or_dispatcher() -> None:
    """Merge/dispatcher completions must not wake the writer (fan-out deleted).

    Dispatching one exact-PR generation per merged PR before deployment
    burned premium model runs whose persistence then failed the
    deployed-before-publish gate. Only Deploy Production completion drives
    recovery, which selects the oldest missing deployed source.
    """
    workflow = _release_writer()
    triggers = workflow.get(True) or workflow.get("on") or {}
    workflow_run = triggers.get("workflow_run") or {}
    workflows = workflow_run.get("workflows") or []
    assert "Factory Ready Merge Drain" not in workflows
    assert "Fixed Model Factory Dispatcher" not in workflows
    assert workflows == ["Deploy Production"]
    types = workflow_run.get("types") or []
    assert "completed" in types


def test_release_writer_has_no_dispatch_missed_fanout() -> None:
    """No job may fan out exact-PR dispatches for recently merged PRs."""
    workflow = _release_writer()
    jobs = workflow["jobs"]
    assert "dispatch-missed" not in jobs
    for job in jobs.values():
        run_scripts = "\n".join(
            str(step.get("run", "")) for step in job.get("steps") or []
        )
        assert "30 minutes ago" not in run_scripts


def test_generate_and_persist_only_handle_exact_pr_events() -> None:
    """workflow_run recovery dispatches; it must not run model/persist directly."""
    workflow = _release_writer()
    generate_if = str(workflow["jobs"]["generate"].get("if", ""))
    assert "workflow_dispatch" in generate_if
    assert "pull_request_target" in generate_if
    assert "workflow_run" not in generate_if


def test_workflow_run_names_match_installed_merge_workflows() -> None:
    """Finding 1: recovery triggers must name real workflow `name:` values exactly.

    GitHub matches ``workflow_run.workflows`` against the triggering workflow's
    ``name:`` field, not its filename. A stale or invented name silently never
    fires, which is the original 'factory releases never start' defect.
    """
    workflow = _release_writer()
    triggers = workflow.get(True) or workflow.get("on") or {}
    configured = set((triggers.get("workflow_run") or {}).get("workflows") or [])
    assert configured, "workflow_run must name at least one factory merge workflow"

    installed_names: set[str] = set()
    for path in WORKFLOWS_DIR.glob("*.yml"):
        parsed = yaml.safe_load(path.read_text(encoding="utf-8")) or {}
        name = parsed.get("name")
        if isinstance(name, str):
            installed_names.add(name)

    unknown = configured - installed_names
    assert not unknown, f"workflow_run names do not match any installed workflow: {sorted(unknown)}"


def test_release_writer_triggers_recovery_after_successful_deploy() -> None:
    """A missed or failed writer event is retried from deployed provenance."""
    workflow = _release_writer()
    triggers = workflow.get(True) or workflow.get("on") or {}
    workflow_run = triggers.get("workflow_run") or {}
    assert "Deploy Production" in (workflow_run.get("workflows") or [])
    assert "completed" in (workflow_run.get("types") or [])


def test_recovery_job_selects_oldest_missing_deployed_source() -> None:
    """Recovery uses the bounded selector, then dispatches one exact PR run."""
    workflow = _release_writer()
    recover = workflow["jobs"].get("recover")
    assert recover is not None, "deployment-driven recovery job is required"
    condition = str(recover.get("if", ""))
    assert "Deploy Production" in condition
    assert "success" in condition
    run_scripts = "\n".join(str(step.get("run", "")) for step in recover.get("steps") or [])
    assert "release_recovery.py select" in run_scripts
    assert "--lookback-hours" in run_scripts
    assert "gh workflow run release-writer.yml" in run_scripts
    assert "pr_number" in run_scripts
    # Recovery dispatches; the model and publisher jobs remain separate.
    assert "release_reconcile.py" not in run_scripts


def test_only_recover_job_responds_to_workflow_run() -> None:
    """Deploy-driven recovery is the sole workflow_run path; no double-dispatch."""
    workflow = _release_writer()
    for name, job in workflow["jobs"].items():
        condition = str(job.get("if", ""))
        if "workflow_run" in condition:
            assert name == "recover"


def test_persist_reproves_deployment_before_loading_credentials() -> None:
    """An undeployed merge must never be announced (issue #4810)."""
    workflow = _release_writer()
    persist = workflow["jobs"]["persist"]
    checkout = (persist.get("steps") or [])[0]
    assert checkout.get("with", {}).get("fetch-depth") == 0
    run_scripts = [str(step.get("run", "")) for step in persist.get("steps") or []]
    verify_index = next(
        index for index, script in enumerate(run_scripts) if "verify-deployed" in script
    )
    credential_index = next(
        index for index, script in enumerate(run_scripts) if "add-mask" in script
    )
    assert verify_index < credential_index


def test_persist_grounds_complete_test_only_candidates() -> None:
    """Developer-only test diffs are recorded internal, never shown to readers."""
    workflow = _release_writer()
    run_scripts = "\n".join(
        str(step.get("run", ""))
        for step in workflow["jobs"]["persist"].get("steps") or []
    )
    assert "release_recovery.py ground-candidate" in run_scripts

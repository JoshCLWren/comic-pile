"""Workflow wiring for the Release writer deploy wait (#7436)."""

from __future__ import annotations

import subprocess
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = ROOT / ".github" / "workflows" / "release-writer.yml"
ARTIFACT = "release-writer-candidate-pr-"


def _workflow() -> dict:
    return yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))


def _steps(job: str) -> list[dict]:
    return list(_workflow()["jobs"][job]["steps"])


def _step(job: str, name: str) -> dict:
    return next(step for step in _steps(job) if step.get("name") == name)


def test_sweep_schedule_is_bounded_and_runs_only_recovery() -> None:
    """The sweep runs every six hours and starts only the bounded recovery job."""
    workflow = _workflow()
    triggers = workflow.get(True) or workflow.get("on") or {}
    crons = [entry["cron"] for entry in triggers["schedule"]]
    assert crons == ["41 */6 * * *"]
    assert "schedule" in str(workflow["jobs"]["recover"]["if"])
    for job in ("generate", "persist"):
        assert "schedule" not in str(workflow["jobs"][job].get("if", ""))
    recover_scripts = "\n".join(str(s.get("run", "")) for s in _steps("recover"))
    assert "inputs.lookback_hours || '72'" in str(_steps("recover"))
    assert "release_recovery.py select" in recover_scripts


def test_merge_time_persist_waits_instead_of_failing() -> None:
    """The merge run waits for the deploy, and recovery keeps the strict gate."""
    verify = _step("persist", "Verify selected merge is live in production")
    assert verify["id"] == "deploy"
    script = str(verify["run"])
    assert "pull_request_target" in script
    assert "release_deploy_wait.py" in script
    # Recovery-dispatched runs keep the strict gate.
    assert "release_recovery.py verify-deployed" in script
    assert 'echo "deployed=true" >> "$GITHUB_OUTPUT"' in script


def test_ledger_steps_run_only_when_production_contains_the_merge() -> None:
    """Grounding and publishing run only after the deploy check passes."""
    names = [str(step.get("name")) for step in _steps("persist")]
    verify_index = names.index("Verify selected merge is live in production")
    for name in (
        "Ground complete test-only candidates as internal",
        "Validate and publish directly to Neon",
    ):
        assert names.index(name) > verify_index
        assert "steps.deploy.outputs.deployed == 'true'" in str(_step("persist", name)["if"])


def test_candidate_artifact_is_per_pr_and_kept_for_the_lookback() -> None:
    """The candidate artifact has one name per pull request and lasts seven days."""
    upload = _step("generate", "Upload candidate (no secrets)")["with"]
    download = _step("persist", "Download staged candidate")["with"]
    assert str(upload["name"]).startswith(ARTIFACT)
    assert upload["name"] == download["name"]
    assert int(upload["retention-days"]) >= 7


def test_dispatched_runs_reuse_the_merge_time_candidate_before_the_model() -> None:
    """A recovery run reuses the merge-time note before any model step runs."""
    steps = _steps("generate")
    names = [str(step.get("name")) for step in steps]
    find = _step("generate", "Find the merge-time candidate")
    download = _step("generate", "Download the merge-time candidate")
    adopt = _step("generate", "Adopt the merge-time candidate")
    assert "workflow_dispatch" in str(find["if"])
    assert download["uses"].startswith("actions/download-artifact@")
    assert download.get("continue-on-error") is True
    assert str(download["with"]["name"]).startswith(ARTIFACT)
    assert "steps.find_reuse.outputs.run_id" in str(download["with"]["run-id"])
    assert adopt["id"] == "reuse"
    assert names.index("Adopt the merge-time candidate") < names.index(
        "Classify complete test-only diffs without a model"
    )
    for name in (
        "Classify complete test-only diffs without a model",
        "Install OpenCode CLI",
        "Install pinned model discovery",
        "Select healthy NVIDIA models",
        "Generate one staged candidate (no DB credentials)",
    ):
        assert "steps.reuse.outputs.reused != 'true'" in str(_step("generate", name)["if"])
    # The merge-time candidate never carries a database credential.
    for step in (find, download, adopt):
        assert "NEON" not in str(step)


def test_recovery_reads_the_ledger_once_per_deployed_revision() -> None:
    """#7623: one connection answers selection plus coverage.

    A watermark suppresses a repeat read for a deployed revision that is fully
    covered.
    """
    select = _step("recover", "Select oldest missing deployed source")
    script = str(select["run"])
    assert "release_recovery.py select" in script
    assert "verify-coverage" not in script
    assert "--summary-markdown" in script

    restore = _step("recover", "Restore the last completed recovery for this deploy")
    assert restore["with"]["key"] == (
        "release-recovery-watermark-default-v2-${{ steps.deployed_revision.outputs.sha }}"
    )
    assert "steps.recovery_watermark.outputs.cache-hit != 'true'" in str(select["if"])

    save = _step("recover", "Record the completed recovery for this deploy")
    assert save["with"]["key"] == restore["with"]["key"]
    assert restore["with"]["key"] != (
        "release-recovery-watermark-${{ steps.deployed_revision.outputs.sha }}"
    )
    assert "restore-keys" not in restore["with"]
    condition = " ".join(str(save["if"]).split())
    assert "steps.select.outputs.needed == 'false'" in condition
    assert "success()" in condition


def test_overlapping_recoveries_cancel_instead_of_queueing() -> None:
    """#7623: a newer deploy event replaces a queued duplicate recovery."""
    concurrency = _workflow()["jobs"]["recover"]["concurrency"]
    assert concurrency["group"] == "release-writer-recovery"
    assert concurrency["cancel-in-progress"] is True


def test_custom_recovery_windows_cannot_reuse_or_save_the_default_watermark(
    tmp_path: Path,
) -> None:
    """Custom recovery windows neither restore nor save the default watermark."""
    restore = _step("recover", "Restore the last completed recovery for this deploy")
    save = _step("recover", "Record the completed recovery for this deploy")
    gateway = "steps.recovery_window.outputs.default == 'true'"
    assert gateway in str(restore["if"])
    assert gateway in str(save["if"])
    window = _step("recover", "Determine default recovery window")
    assert window["env"] == {
        "LOOKBACK_HOURS": "${{ inputs.lookback_hours || '72' }}",
        "SINCE": "${{ inputs.since || '' }}",
    }
    select = _step("recover", "Select oldest missing deployed source")
    for key in ("LOOKBACK_HOURS", "SINCE"):
        assert window["env"][key] == select["env"][key]
    steps = [step.get("id") for step in _steps("recover")]
    assert steps.index(window["id"]) < steps.index("recovery_watermark")
    assert "steps.recovery_watermark.outputs.cache-hit != 'true'" in str(select["if"])

    output = tmp_path / "window-output"
    for hours, since, is_default in (
        ("72", "", "true"),
        ("24", "", "false"),
        ("168", "", "false"),
        ("72", "2026-12-01T00:00:00Z", "false"),
        ("72", "invalid", "false"),
        ("0", "", "false"),
    ):
        output.write_text("", encoding="utf-8")
        subprocess.run(
            ["bash", "-c", window["run"]],
            check=True,
            env={
                "LOOKBACK_HOURS": hours,
                "SINCE": since,
                "GITHUB_OUTPUT": str(output),
            },
        )
        assert output.read_text(encoding="utf-8") == f"default={is_default}\n"

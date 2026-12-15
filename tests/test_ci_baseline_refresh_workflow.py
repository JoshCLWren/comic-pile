"""Contract tests for the scheduled CI shard-baseline refresh workflow."""

from __future__ import annotations

from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW_PATH = ROOT / ".github" / "workflows" / "ci-baseline-refresh.yml"


def _workflow() -> dict[object, object]:
    """Load the baseline-refresh workflow as YAML."""
    loaded = yaml.safe_load(WORKFLOW_PATH.read_text(encoding="utf-8"))
    assert isinstance(loaded, dict)
    return loaded


def _triggers(workflow: dict[object, object]) -> dict[object, object]:
    """Return the workflow trigger mapping regardless of PyYAML's ``on`` key typing."""
    triggers = workflow.get("on", workflow.get(True))
    assert isinstance(triggers, dict)
    return triggers


def _job(workflow: dict[object, object]) -> dict[object, object]:
    """Return the single refresh job definition."""
    jobs = workflow.get("jobs")
    assert isinstance(jobs, dict)
    assert set(jobs) == {"refresh"}
    job = jobs["refresh"]
    assert isinstance(job, dict)
    return job


def _steps() -> list[dict[object, object]]:
    """Return the refresh job's ordered steps."""
    steps = _job(_workflow()).get("steps")
    assert isinstance(steps, list)
    assert all(isinstance(step, dict) for step in steps)
    return steps


def _step_index(steps: list[dict[object, object]], name: str) -> int:
    """Return the index of the step with the given name."""
    for index, step in enumerate(steps):
        if step.get("name") == name:
            return index
    raise AssertionError(f"no step named {name!r}")


def _all_run_text() -> str:
    """Concatenate every step's run script for content assertions."""
    return "\n".join(str(step.get("run", "")) for step in _steps())


def test_workflow_triggers_on_schedule_and_dispatch_only() -> None:
    """Weekly schedule plus manual dispatch; never on pull-request events."""
    triggers = _triggers(_workflow())
    assert set(triggers) == {"schedule", "workflow_dispatch"}
    schedule = triggers["schedule"]
    assert isinstance(schedule, list) and len(schedule) == 1
    cron = schedule[0]["cron"]
    fields = cron.split()
    assert fields[2:] == ["*", "*", "1"], "weekly on Mondays"


def test_permissions_are_least_privilege_with_writes_only_on_refresh_job() -> None:
    """Top level is read-only; writes exist only on the refresh job."""
    workflow = _workflow()
    assert workflow.get("permissions") == {"contents": "read"}
    assert _job(workflow).get("permissions") == {
        "contents": "write",
        "pull-requests": "write",
        "actions": "read",
    }
    text = WORKFLOW_PATH.read_text(encoding="utf-8")
    assert "${{ secrets." not in text
    assert "github.token" in text


def test_regeneration_uses_existing_fail_closed_update_modes() -> None:
    """Durations come from the assignment scripts' own update modes."""
    text = _all_run_text()
    assert "vitest_shard_assignment.mjs --update-baseline" in text
    assert "rust_test_shards.py --update-baseline" in text
    assert "--list-json" in text
    assert "cargo nextest list" in text
    assert "gh run view --job" in text
    assert "steps.source.outputs.run_sha" in WORKFLOW_PATH.read_text(encoding="utf-8")


def test_pull_request_is_created_only_when_a_baseline_changed() -> None:
    """Commit/push/PR steps are gated on the detected-change output."""
    steps = _steps()
    detect = steps[_step_index(steps, "Detect baseline changes")]
    assert detect.get("id") == "changes"
    detect_run = str(detect.get("run", ""))
    assert "git diff --quiet" in detect_run
    assert "scripts/vitest_shard_durations.json" in detect_run
    assert "scripts/rust_test_durations.json" in detect_run
    for name in (
        "Commit and push the refreshed baselines",
        "Open or update the refresh pull request",
    ):
        step = steps[_step_index(steps, name)]
        assert step.get("if") == "steps.changes.outputs.changed == 'true'"
    order = [
        _step_index(steps, "Test the refresh workflow contract"),
        _step_index(steps, "Regenerate both baselines through the fail-closed update modes"),
        _step_index(steps, "Detect baseline changes"),
        _step_index(steps, "Commit and push the refreshed baselines"),
        _step_index(steps, "Open or update the refresh pull request"),
    ]
    assert order == sorted(order)
    assert "--force-with-lease" in _all_run_text()
    # The lease push must first fetch the remote tip into the tracking ref,
    # or the first update push after an existing bot branch rejects.
    push_run = str(
        steps[_step_index(steps, "Commit and push the refreshed baselines")].get("run", "")
    )
    fetch_at = push_run.index("refs/remotes/origin/ci/baseline-refresh")
    assert "git fetch origin" in push_run[:fetch_at]
    assert fetch_at < push_run.index("git push --force-with-lease")

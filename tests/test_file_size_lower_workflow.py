"""Contract tests for the scheduled file-size cap lowering workflow."""

from __future__ import annotations

from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW_PATH = ROOT / ".github" / "workflows" / "file-size-lower.yml"


def _workflow() -> dict[object, object]:
    """Load the lowering workflow as YAML."""
    loaded = yaml.safe_load(WORKFLOW_PATH.read_text(encoding="utf-8"))
    assert isinstance(loaded, dict)
    return loaded


def _triggers(workflow: dict[object, object]) -> dict[object, object]:
    """Return the workflow trigger mapping regardless of PyYAML's ``on`` key typing."""
    triggers = workflow.get("on", workflow.get(True))
    assert isinstance(triggers, dict)
    return triggers


def _job(workflow: dict[object, object]) -> dict[object, object]:
    """Return the single lowering job definition."""
    jobs = workflow.get("jobs")
    assert isinstance(jobs, dict)
    assert set(jobs) == {"lower"}
    job = jobs["lower"]
    assert isinstance(job, dict)
    return job


def _steps() -> list[dict[object, object]]:
    """Return the lowering job's ordered steps."""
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


def _run(name: str) -> str:
    """Return the run script of the named step."""
    steps = _steps()
    return str(steps[_step_index(steps, name)].get("run", ""))


def test_workflow_triggers_on_schedule_and_dispatch_only() -> None:
    """Weekly schedule plus manual dispatch; never on pull-request events."""
    triggers = _triggers(_workflow())
    assert set(triggers) == {"schedule", "workflow_dispatch"}
    schedule = triggers["schedule"]
    assert isinstance(schedule, list) and len(schedule) == 1
    assert schedule[0]["cron"].split()[2:] == ["*", "*", "1"], "weekly on Mondays"


def test_permissions_are_least_privilege_with_writes_only_on_lower_job() -> None:
    """Top level is read-only; writes exist only on the lowering job."""
    workflow = _workflow()
    assert workflow.get("permissions") == {"contents": "read"}
    assert _job(workflow).get("permissions") == {
        "contents": "write",
        "pull-requests": "write",
    }
    text = WORKFLOW_PATH.read_text(encoding="utf-8")
    assert "${{ secrets." not in text
    assert "github.token" in text


def test_durable_writer_is_never_cancelled() -> None:
    """A run that pushes a branch is never cancelled by a newer run."""
    concurrency = _workflow()["concurrency"]
    assert concurrency == {"group": "file-size-lower", "cancel-in-progress": False}


def test_records_change_only_through_the_lower_only_mode() -> None:
    """The workflow uses --lower and never the rebaseline mode that can raise caps."""
    text = WORKFLOW_PATH.read_text(encoding="utf-8")
    assert "python3 scripts/check_file_size.py --lower" in text
    assert "--rebaseline" not in text
    steps = _steps()
    checkout = steps[_step_index(steps, "Check out main")]
    assert checkout.get("with") == {"ref": "main", "persist-credentials": False}


def test_audit_rejects_any_cap_that_does_not_decrease() -> None:
    """The audit fails on an added record or a cap that did not go down."""
    audit = _run("Audit that every record change lowers a cap")
    assert "lowering never adds records" in audit
    assert "int(new_cap) >= int(old_cap)" in audit
    assert "sys.exit(1)" in audit
    assert "FILE_SIZE_BASE_REF=HEAD python3 scripts/check_file_size.py" in audit


def test_pull_request_is_created_only_when_a_record_changed() -> None:
    """Commit, push and PR steps are gated on the detected-change output."""
    steps = _steps()
    detect = steps[_step_index(steps, "Detect record changes")]
    assert detect.get("id") == "changes"
    assert ".file-size-baseline/" in str(detect.get("run", ""))
    for name in (
        "Commit and push the lowered records",
        "Open or update the lowering pull request",
    ):
        step = steps[_step_index(steps, name)]
        assert step.get("if") == "steps.changes.outputs.changed == 'true'"
    order = [
        _step_index(steps, "Test the lowering workflow and script contracts"),
        _step_index(steps, "Place the lowered records on a branch from main"),
        _step_index(steps, "Audit that every record change lowers a cap"),
        _step_index(steps, "Detect record changes"),
        _step_index(steps, "Commit and push the lowered records"),
        _step_index(steps, "Open or update the lowering pull request"),
    ]
    assert order == sorted(order)
    push = _run("Commit and push the lowered records")
    assert "git add -A -- .file-size-baseline/" in push
    # The lease push must first fetch the remote tip into the tracking ref,
    # or the first update push after an existing bot branch rejects.
    fetch_at = push.index("refs/remotes/origin/ci/file-size-lower")
    assert "git fetch origin" in push[:fetch_at]
    assert fetch_at < push.index("git push --force-with-lease")

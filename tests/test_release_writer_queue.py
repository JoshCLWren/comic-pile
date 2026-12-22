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

import json
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest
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
        run_scripts = "\n".join(str(step.get("run", "")) for step in job.get("steps") or [])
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
        str(step.get("run", "")) for step in workflow["jobs"]["persist"].get("steps") or []
    )
    assert "release_recovery.py ground-candidate" in run_scripts


def _generate_steps() -> list[dict]:
    return list(_release_writer()["jobs"]["generate"]["steps"])


def test_generate_classifies_test_only_before_the_model_steps() -> None:
    """Complete test-only diffs skip the model; everything else still runs it."""
    steps = _generate_steps()
    names = [str(step.get("name")) for step in steps]
    classify = next(step for step in steps if step.get("id") == "classify")
    assert names.index("Classify complete test-only diffs without a model") < names.index(
        "Install OpenCode CLI"
    )
    script = str(classify["run"])
    assert "_changed_files" in script and "is_test_file" in script
    for name in (
        "Install OpenCode CLI",
        "Install pinned model discovery",
        "Select healthy NVIDIA models",
        "Generate one staged candidate (no DB credentials)",
    ):
        step = steps[names.index(name)]
        condition = str(step.get("if", ""))
        assert "steps.classify.outputs.test_only" in condition
        assert "!= 'true'" in condition
    upload = steps[names.index("Upload candidate (no secrets)")]
    assert "test_only" not in str(upload.get("if", ""))


def test_persist_is_not_gated_on_the_test_only_classification() -> None:
    """Persist (deployment gate + publisher) runs exactly as before."""
    persist = _release_writer()["jobs"]["persist"]
    needs = persist.get("needs")
    assert needs == "generate" or "generate" in needs
    assert "classify" not in str(persist.get("if", ""))
    assert "test_only" not in str(persist.get("if", ""))


def _classify_python() -> str:
    classify = next(step for step in _generate_steps() if step.get("id") == "classify")
    return str(classify["run"]).split("<<'PY'\n", 1)[1].rsplit("\nPY", 1)[0]


class _ClassifyStub:
    def __init__(self, changed: list[dict], complete: bool, *, fail: bool = False) -> None:
        self.changed = changed
        self.complete = complete
        self.fail = fail

    def _fetch_one(self, _repo: str, number: int) -> SimpleNamespace:
        if self.fail:
            raise RuntimeError("api down")
        return SimpleNamespace(
            number=number,
            merged_at="2026-12-01T00:00:00Z",
            merge_commit_sha="a" * 40,
            title="t",
        )

    def _changed_files(self, _repo: str, _number: int) -> tuple[list[dict], bool]:
        return self.changed, self.complete

    @staticmethod
    def is_test_file(name: str) -> bool:
        return name.endswith(".test.ts") or name.startswith("tests/")


def _run_classify(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path, stub: _ClassifyStub
) -> tuple[str, Path]:
    stage = tmp_path / "candidate.json"
    output = tmp_path / "github-output.txt"
    output.write_text("", encoding="utf-8")
    monkeypatch.setitem(sys.modules, "release_recovery", stub)
    monkeypatch.setenv("GITHUB_REPOSITORY", "acme/widgets")
    monkeypatch.setenv("INPUT_PR", "301")
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))
    monkeypatch.setenv("RELEASE_WRITER_STAGE_FILE", str(stage))
    exec(compile(_classify_python(), "classify", "exec"), {})
    return output.read_text(encoding="utf-8"), stage


def test_classify_stages_an_internal_record_for_complete_test_only_diffs(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    """A complete test-only diff stages the exact internal record, no model needed."""
    stub = _ClassifyStub(
        [
            {"filename": "frontend/src/unit/useBugReport.test.ts"},
            {"filename": "tests/test_release_writer_queue.py"},
        ],
        True,
    )
    output, stage = _run_classify(monkeypatch, tmp_path, stub)
    assert "test_only=true" in output
    record = json.loads(stage.read_text(encoding="utf-8"))
    assert record["visibility"] == "internal"
    assert record["category"] == "Internal"
    assert record["source_pr_number"] == 301
    assert record["source_merge_sha"] == "a" * 40
    assert record["provenance_json"]["classification"] == "internal"
    assert record["provenance_json"]["reader_reachable"] is False


def test_classify_falls_back_to_the_model_on_any_doubt(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    """Mixed, incomplete, or erroring classification must never skip the model."""
    cases = [
        _ClassifyStub([{"filename": "frontend/src/app.ts"}], True),
        _ClassifyStub([{"filename": "tests/test_x.py"}], False),
        _ClassifyStub([], True),
        _ClassifyStub([{"filename": "tests/test_x.py"}], True, fail=True),
    ]
    for index, stub in enumerate(cases):
        case_dir = tmp_path / str(index)
        case_dir.mkdir()
        output, stage = _run_classify(monkeypatch, case_dir, stub)
        assert "test_only=false" in output, index
        assert not stage.exists(), index

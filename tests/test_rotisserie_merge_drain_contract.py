"""Guard the merge drain's adopter wiring, including retired inputs."""

from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github" / "workflows"


def test_merge_drain_caller_drops_retired_coderabbit_jev_input() -> None:
    """The drain no longer requests CodeRabbit, so its caller passes no unused Jev key."""
    drain = yaml.safe_load(
        (WORKFLOWS / "factory-ready-merge-drain.yml").read_text(encoding="utf-8")
    )
    drain_secrets = drain["jobs"]["rotisserie"].get("secrets") or {}
    assert "OPENROUTER_JEV_API_KEY" not in drain_secrets
    # Jev still ranks ordinary factory work; that dispatcher wiring stays intact.
    dispatch = (WORKFLOWS / "fixed-model-factory-dispatch.yml").read_text(encoding="utf-8")
    assert "OPENROUTER_JEV_API_KEY" in dispatch


def test_merge_drain_races_current_heads_on_successful_ci() -> None:
    """Late CI green wakes the existing merge gate without cancelling writers."""
    workflow = yaml.safe_load((WORKFLOWS / "factory-ready-merge-drain.yml").read_text(encoding="utf-8"))
    triggers = workflow[True] if True in workflow else workflow["on"]
    assert triggers["workflow_run"] == {"workflows": ["CI"], "types": ["completed"]}
    assert triggers["workflow_dispatch"]["inputs"]["current-head-race"]["default"] is True
    assert workflow["concurrency"]["cancel-in-progress"] is False
    job = workflow["jobs"]["rotisserie"]
    assert job["if"] == (
        "${{ github.event_name != 'workflow_run' || "
        "github.event.workflow_run.conclusion == 'success' }}"
    )
    assert job["with"]["current-head-race"] == (
        "${{ github.event_name != 'workflow_dispatch' || inputs.current-head-race == true }}"
    )
    assert job["uses"] == (
        "JoshCLWren/rotisserie/.github/workflows/factory-ready-merge-drain.yml@main"
    )
    assert job["cache-mode"] == "read"

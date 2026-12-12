"""Comic Pile's side of the Rotisserie factory contract.

The factory code and its tests live in JoshCLWren/rotisserie. These checks cover
what stays in this repository: app workflows the factory relies on, the
installed factory workflows, and the adopter configuration.
"""

from __future__ import annotations

import re
import subprocess
import tomllib
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github" / "workflows"
RUNTIME_STEP = "rotisserie-factory-runtime"
REUSABLE = re.compile(r"^JoshCLWren/rotisserie/\.github/workflows/(?P<name>[a-z0-9-]+\.yml)@main$")


def _installed_workflows() -> list[Path]:
    return sorted(
        path for path in WORKFLOWS.glob("*.yml") if RUNTIME_STEP in path.read_text(encoding="utf-8")
    )


def _callers() -> dict[Path, dict]:
    found = {}
    for path in sorted(WORKFLOWS.glob("*.yml")):
        workflow = yaml.safe_load(path.read_text(encoding="utf-8"))
        jobs = workflow.get("jobs") or {}
        if any(REUSABLE.match(str(job.get("uses", ""))) for job in jobs.values()):
            found[path] = workflow
    return found


def test_deploy_production_dedupes_factory_dispatches_and_serializes_runs() -> None:
    """Factory merges dispatch Deploy Production; manual runs stay distinguishable."""
    text = (WORKFLOWS / "deploy-production.yml").read_text(encoding="utf-8")
    workflow = yaml.safe_load(text)
    triggers = workflow[True] if True in workflow else workflow["on"]
    source = triggers["workflow_dispatch"]["inputs"]["source"]
    assert source["default"] == "manual"
    assert source["type"] == "choice"
    assert {"manual", "factory-merge"} <= set(source["options"])
    run_name = workflow["run-name"]
    assert "inputs.source" in run_name and "inputs.reason" in run_name
    assert "Deploy Production [source={0}]" in run_name
    assert workflow["concurrency"] == {"group": "vercel-production", "cancel-in-progress": False}
    assert "DISPATCH_SOURCE: ${{ github.event.inputs.source || 'manual' }}" in text
    assert (
        '"$GITHUB_EVENT_NAME" == "workflow_dispatch" && "$DISPATCH_SOURCE" != "factory-merge"'
        in text
    )
    preflight = workflow["jobs"]["preflight"]
    assert preflight["steps"][0]["with"]["ref"] == "main"


def test_revision_is_published_before_preflight_dependencies() -> None:
    """A selected checkout remains attributable even when setup/preflight fails."""
    deploy = (WORKFLOWS / "deploy-production.yml").read_text(encoding="utf-8")
    preflight = deploy.split("  preflight:")[1].split("  deploy:")[0]
    assert preflight.index("Publish selected deployment revision") < preflight.index(
        "Require Vercel token"
    )
    assert "deployment-attempt-${{ github.run_attempt }}" in preflight
    assert "run_attempt: $run_attempt" in preflight
    assert "steps.revision.outputs.deploy_sha" in preflight


def test_recovery_workflow_uses_trusted_main_and_heartbeat() -> None:
    """Repair reconciliation runs on failures and latched freezes without secrets."""
    workflow = (WORKFLOWS / "production-deploy-recovery.yml").read_text(encoding="utf-8")
    assert "workflows: [Deploy Production]" in workflow
    assert "cron:" in workflow
    assert "ref: main" in workflow
    assert "secrets." not in workflow
    deploy = (WORKFLOWS / "deploy-production.yml").read_text(encoding="utf-8")
    assert 'COMICPILE_BUILD_SHA="$(git rev-parse HEAD)"' in deploy
    assert "--prebuilt" in deploy
    assert "--meta comicpileBuildMode=prebuilt" in deploy
    assert ".build.revision == $sha" in deploy


def test_main_health_reporting_does_not_create_tickets() -> None:
    """Main health stays an observable CI signal, never a backlog producer."""
    gate = (WORKFLOWS / "main-health-gate.yml").read_text(encoding="utf-8")
    assert "workflow_run:" in gate
    assert "types: [completed]" in gate
    assert "github.event.workflow_run.conclusion" in gate
    assert "issues: write" not in gate
    assert "gh issue create" not in gate
    assert "gh issue close" not in gate
    assert "Open or refresh main-breakage" not in gate
    assert "Auto-close main-breakage" not in gate


def test_pr_ci_cancels_superseded_heads_without_canceling_main() -> None:
    """PR CI cancels stale heads while main-branch CI stays non-canceling."""
    ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
    assert (
        "group: ci-${{ github.workflow }}-${{ github.event.pull_request.number || github.ref }}"
        in ci
    )
    assert "cancel-in-progress: ${{ github.event_name == 'pull_request' }}" in ci


def test_ci_summary_keeps_workflow_and_shell_gates_without_factory_tests() -> None:
    """Factory tests run in Rotisserie; Comic Pile CI still lints every workflow and script."""
    ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
    summary = yaml.safe_load(ci)["jobs"]["check-all-jobs"]
    assert {"script-checks", "factory-actionlint", "factory-shellcheck"} <= set(summary["needs"])
    assert "factory-complete-tests" not in ci
    assert "tests/test_factory_" not in ci
    assert "test_factory_ci_scope.py" in ci
    assert "factory-fast-merge-wakeup:" not in ci
    assert "actions: write" not in ci


def test_installed_factory_workflows_track_rotisserie_main() -> None:
    """Every installed workflow runs the latest Rotisserie main, without secrets."""
    installed = _installed_workflows()
    assert installed
    refs = set()
    for path in installed:
        workflow = yaml.safe_load(path.read_text(encoding="utf-8"))
        for job in (workflow.get("jobs") or {}).values():
            for step in job.get("steps") or []:
                options = step.get("with") or {}
                if options.get("repository") == "JoshCLWren/rotisserie" and "runtime" in str(
                    options.get("path", "")
                ):
                    refs.add(options["ref"])
                    assert options["persist-credentials"] is False, path.name
                    assert "ssh-key" not in options, path.name
    assert refs == {"main"}


def test_factory_workflows_are_thin_callers_of_rotisserie_main() -> None:
    """Factory logic lives in Rotisserie; each caller here names its secrets explicitly."""
    callers = _callers()
    assert len(callers) > 30
    for path, workflow in callers.items():
        assert list(workflow["jobs"]) == ["rotisserie"], path.name
        job = workflow["jobs"]["rotisserie"]
        assert set(job) <= {"cache-mode", "uses", "with", "secrets"}, path.name
        called = REUSABLE.match(job["uses"])
        assert called is not None and called["name"] == path.name, path.name
        assert job.get("secrets") != "inherit", path.name
        assert "permissions" in workflow, path.name
    assert not (WORKFLOWS / "free-model-factory-run.yml").exists()


def test_factory_code_is_not_tracked_here() -> None:
    """Factory scripts and tests belong to Rotisserie; a tracked copy blocks the overlay."""
    tracked = subprocess.run(
        ["git", "ls-files", ".github/scripts", "tests", "scripts", ".agents/skills"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    ).stdout.splitlines()
    factory = [
        path
        for path in tracked
        if path not in {"scripts/factory_ci_scope.py", "scripts/test_factory_ci_scope.py", "scripts/factory-run"}
        and re.search(r"(^|/)(test_)?factory[_-]", path)
        or path.startswith((".agents/skills/local-factory-", ".agents/skills/crouton-factory-"))
    ]
    assert factory == []


def test_adopter_config_names_this_repository() -> None:
    """The adopter config keeps this repository and its existing marker namespace."""
    config = tomllib.loads((ROOT / ".rotisserie" / "config.toml").read_text(encoding="utf-8"))
    assert config["repository"] == {
        "host": "github.com",
        "owner": "JoshCLWren",
        "name": "comic-pile",
    }
    assert config["markers"]["namespace"] == "comic-pile-factory"


def test_adopter_config_configures_cohere_eval_provider_lane() -> None:
    """Issue #6690: cohere-eval is an active free-evaluation provider lane.

    Bound to COHERE_API_KEY (free evaluation key only, never paid production),
    Cohere Command A+, the OpenAI-compatible base URL, and the documented
    1K evaluation-requests-per-month allowance. The lane must not be treated as
    paid production capacity.
    """
    config = tomllib.loads((ROOT / ".rotisserie" / "config.toml").read_text(encoding="utf-8"))
    providers = config.get("providers", {})
    assert "cohere-eval" in providers, providers.keys()
    lane = providers["cohere-eval"]
    assert lane["provider"] == "cohere"
    assert lane["credential"] == "COHERE_API_KEY"
    assert lane["endpoint"] == "https://api.cohere.ai/compatibility/v1"
    assert lane["name"] == "Cohere Command A+ Evaluation"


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


def test_no_tracked_workflow_requests_coderabbit_reviews() -> None:
    """Tracked ComicPile workflows only: no local request, schedule or wait marker.

    The live reusable drain lives in Rotisserie (#415/#416). Its removal is
    verified by the recorded merge-drain run, not by this repository guard.
    """
    request_markers = ("@coderabbitai", "coderabbitai review", "hourly_coderabbit_review.py")
    for path in sorted(WORKFLOWS.glob("*.yml")):
        text = path.read_text(encoding="utf-8").lower()
        for marker in request_markers:
            assert marker not in text, (
                f"tracked workflow {path.name} requests CodeRabbit via {marker}"
            )


def test_agent_instructions_drop_stale_coderabbit_waiting() -> None:
    """Stale monitoring instructions are gone; the narrow legacy advisory note remains."""
    orchestrator = (ROOT / ".claude" / "skills" / "orchestrator" / "SKILL.md").read_text(
        encoding="utf-8"
    )
    visibility = (ROOT / "docs" / "FACTORY_GITHUB_VISIBILITY.md").read_text(encoding="utf-8")
    for text in (orchestrator, visibility):
        lowered = text.lower()
        assert "waiting for coderabbit" not in lowered
        assert "asks jev to request coderabbit" not in lowered
    assert "Historical CodeRabbit review bodies and inline comments stay advisory" in visibility

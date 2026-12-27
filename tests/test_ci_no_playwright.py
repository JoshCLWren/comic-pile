"""Playwright runs nightly only, never in pull request or push CI (#8193)."""

from __future__ import annotations

from test_contributor_ci import ROOT, _run_commands, _steps, _workflow

E2E_WORKFLOW = ROOT / ".github" / "workflows" / "e2e-chromium-regression.yml"


def test_ci_runs_no_playwright() -> None:
    """Browser tests run nightly only, never in pull request or push workflows."""
    playwright_markers = ("playwright", "audit:ui")
    for workflow_path in sorted((ROOT / ".github" / "workflows").glob("*.yml")):
        workflow = _workflow(workflow_path)
        on = workflow.get("on") or workflow.get(True) or {}
        triggers = set(on) if isinstance(on, (dict, list)) else {str(on)}
        if not ({"pull_request", "pull_request_target", "push"} & triggers):
            continue
        for job_name, job in (workflow.get("jobs") or {}).items():
            for step in _steps(job):
                blob = f"{step.get('uses', '')}\n{step.get('run', '')}".lower()
                for marker in playwright_markers:
                    assert marker not in blob, (
                        f"{workflow_path.name}:{job_name} runs Playwright on PR/push ({marker})"
                    )


def test_rendered_audit_runs_nightly_without_privileged_access() -> None:
    """The nightly rendered audit keeps its unprivileged browser-test contract."""
    workflow = _workflow(E2E_WORKFLOW)
    on = workflow.get("on") or workflow.get(True) or {}
    triggers = set(on) if isinstance(on, (dict, list)) else {str(on)}
    assert "pull_request" not in triggers
    assert "push" not in triggers

    job = workflow["jobs"]["rendered-audit"]
    assert job["runs-on"] == "ubuntu-24.04"
    serialized = str(job) + str(_steps(job))
    assert "secrets." not in serialized
    assert "ghcr.io" not in serialized

    commands = _run_commands(job)
    assert "pnpm install --frozen-lockfile" in commands
    assert "pnpm --filter frontend exec playwright install chromium" in commands
    assert "pnpm run audit:ui" in commands

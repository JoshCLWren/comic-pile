"""Lane unification guards for issue #6902.

The scheduled Chromium regression lane and the pull-request UI audit lane
must select their scope from the same canonical inventory selector, and the
devtools dice-playground page must only be served by builds that run
playground-dependent specs. These tests pin that wiring:

* the PR lane selection proof drives the shared runner's actual selection
  path (``frontend/scripts/e2e-regression.mjs --scope p0 --select-only``,
  the same invocation ``scripts/run_ui_audit.sh`` makes) and asserts its
  artifact equals both a direct ``e2e_regression_select.py --scope p0`` run
  and an independent inventory oracle derived from the YAML fragments, so a
  broken scope mapping or a runner that ignores ``--scope`` fails here;
* the PR lane (``scripts/run_ui_audit.sh``) builds with ``BUILD_DICE_PLAYGROUND=1``
  and forwards the audit base URL to the shared runner;
* the isolated audit backend runs with the browser-test contract
  (``TEST_ENVIRONMENT=true``) so fixture-speed browser traffic is not
  throttled;
* playground-dependent specs are excluded from the default (non-regression)
  Playwright config with a pointer to the regression lane, and remain
  runnable in the regression lane.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
RUN_UI_AUDIT = ROOT / "scripts" / "run_ui_audit.sh"
E2E_REGRESSION_RUNNER = ROOT / "frontend" / "scripts" / "e2e-regression.mjs"
SELECTOR = ROOT / "scripts" / "e2e_regression_select.py"
REGRESSION_WORKFLOW = ROOT / ".github" / "workflows" / "e2e-chromium-regression.yml"
CI_WORKFLOW = ROOT / ".github" / "workflows" / "ci.yml"
AUDIT_COMPOSE = ROOT / "docker-compose.ui-audit.yml"
DEFAULT_PLAYWRIGHT = ROOT / "frontend" / "playwright.config.ts"
REGRESSION_PLAYWRIGHT = ROOT / "frontend" / "playwright.regression.config.ts"
VITE_CONFIG = ROOT / "frontend" / "vite.config.ts"
INVENTORY_DIR = ROOT / "docs" / "e2e-behavior-inventory"
SPEC_DIR = ROOT / "frontend" / "src" / "test"
PR_LANE_SELECTION = ROOT / "frontend" / "test-results" / "regression" / "selection.json"

PLAYGROUND_SPECS = (
    "issue-6044-comic-faced-solids.spec.ts",
    "issue-6046-rigid-registration.spec.ts",
    "issue-6104-die-art-layer.spec.ts",
    "issue-6792-special-face-symbols.spec.ts",
)

SHARED_SELECTION_PATH = "test-results/regression/selection.json"


def _run_direct_selector(scope: str, output: Path) -> dict[str, object]:
    """Run the inventory selector directly and return its parsed manifest."""
    result = subprocess.run(
        [sys.executable, str(SELECTOR), "--scope", scope, "--output", str(output)],
        capture_output=True,
        text=True,
        check=False,
    )
    assert result.returncode == 0, result.stderr
    parsed: dict[str, object] = json.loads(output.read_text(encoding="utf-8"))
    return parsed


def _run_runner_selection(scope: str, python: str) -> subprocess.CompletedProcess[str]:
    """Drive the shared runner's selection path for one scope."""
    env = {**os.environ, "E2E_SELECTOR_PYTHON": python}
    return subprocess.run(
        ["node", str(E2E_REGRESSION_RUNNER), "--scope", scope, "--select-only"],
        cwd=ROOT,
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )


def _runner_artifact() -> dict[str, object]:
    """Read the selection artifact the shared runner just wrote."""
    parsed: dict[str, object] = json.loads(PR_LANE_SELECTION.read_text(encoding="utf-8"))
    return parsed


def _inventory_specs_for_priorities(priorities: frozenset[str]) -> set[str]:
    """Derive covered spec basenames from the inventory fragments directly.

    This is an independent oracle: it reads the YAML fragments itself instead
    of importing the selector, so a broken scope mapping in the selector
    diverges from this expectation and fails the lane proof.
    """
    specs: set[str] = set()
    for fragment in sorted(INVENTORY_DIR.glob("*.yaml")):
        if fragment.name == "_meta.yaml":
            continue
        document = yaml.safe_load(fragment.read_text(encoding="utf-8"))
        for behavior in document.get("behaviors") or []:
            if behavior.get("priority") in priorities and behavior.get("status") == "covered":
                specs.update(behavior.get("specs") or [])
    return specs


def test_pr_lane_runs_p0_scope_through_the_shared_runner() -> None:
    """The audit script drives the shared runner with the p0 scope."""
    script = RUN_UI_AUDIT.read_text(encoding="utf-8")
    assert "e2e-regression.mjs" in script
    assert "--scope p0" in script
    assert "--skip-build" in script
    # The audit stack stays up for the whole script, so the specs run against
    # the same base URL the audit used rather than a second, diverging stack.
    assert "BASE_URL=\"$AUDIT_BASE_URL\"" in script


def test_pr_lane_selection_matches_direct_selector_and_inventory(tmp_path: Path) -> None:
    """The PR-lane artifact equals the direct selector output and the oracle."""
    direct = _run_direct_selector("p0", tmp_path / "direct-p0.json")

    result = _run_runner_selection("p0", sys.executable)
    assert result.returncode == 0, result.stderr
    runner_artifact = _runner_artifact()

    assert runner_artifact["schema"] == "comic-pile.e2e-regression-selection.v1"
    assert runner_artifact["scope"] == direct["scope"] == "p0"
    assert runner_artifact["specs"] == direct["specs"]
    assert runner_artifact["specs"], "p0 selection must not be empty"

    # Independent oracle: specs listed by covered P0 behaviors in the raw
    # inventory fragments. If the selector's p0 scope mapping broke (for
    # example selecting P1 instead), this comparison fails.
    runner_specs = runner_artifact["specs"]
    assert isinstance(runner_specs, list)
    assert set(runner_specs) == _inventory_specs_for_priorities(frozenset({"P0"}))
    behaviors = runner_artifact["behaviors"]
    assert isinstance(behaviors, list) and behaviors
    assert {behavior["priority"] for behavior in behaviors} == {"P0"}

    for spec in runner_specs:
        assert (SPEC_DIR / str(spec)).is_file(), f"selected spec missing: {spec}"

    # The regression config consumes this same artifact path.
    config = REGRESSION_PLAYWRIGHT.read_text(encoding="utf-8")
    assert "E2E_REGRESSION_SELECTION" in config
    assert "'test-results/regression/selection.json'" in config


def test_runner_selection_scope_is_not_hardcoded(tmp_path: Path) -> None:
    """A different scope through the runner yields that scope's spec set."""
    direct_p0 = _run_direct_selector("p0", tmp_path / "direct-p0.json")
    direct_p12 = _run_direct_selector("p1-p2", tmp_path / "direct-p12.json")

    result = _run_runner_selection("p1-p2", sys.executable)
    assert result.returncode == 0, result.stderr
    runner_artifact = _runner_artifact()

    assert runner_artifact["scope"] == "p1-p2"
    assert runner_artifact["specs"] == direct_p12["specs"]
    # If the runner ignored --scope and always selected p0, this would pass
    # the equality above only when both scopes coincide; they must differ.
    assert runner_artifact["specs"] != direct_p0["specs"]
    runner_specs = runner_artifact["specs"]
    assert isinstance(runner_specs, list)
    assert set(runner_specs) == _inventory_specs_for_priorities(frozenset({"P1", "P2"}))


def test_runner_fails_closed_when_selector_python_is_missing() -> None:
    """Selection fails (not silently empty) when the selector cannot spawn."""
    result = _run_runner_selection("p0", "/nonexistent/python-does-not-exist")
    assert result.returncode != 0


def test_regression_runner_invokes_the_shared_selector() -> None:
    """The shared runner resolves scopes through the canonical selector."""
    runner = E2E_REGRESSION_RUNNER.read_text(encoding="utf-8")
    assert "e2e_regression_select.py" in runner
    # The default selection artifact is frontend/test-results/regression/selection.json,
    # built via path.join segments.
    assert "'test-results', 'regression', 'selection.json'" in runner


def test_nightly_workflow_invokes_the_same_selector() -> None:
    """The nightly regression workflow writes the shared selection artifact."""
    workflow = REGRESSION_WORKFLOW.read_text(encoding="utf-8")
    assert "scripts/e2e_regression_select.py" in workflow
    assert SHARED_SELECTION_PATH in workflow


def test_audit_build_emits_the_playground_page() -> None:
    """The audit build sets the flag the gated vite entry requires."""
    script = RUN_UI_AUDIT.read_text(encoding="utf-8")
    assert "BUILD_DICE_PLAYGROUND=1" in script
    vite = VITE_CONFIG.read_text(encoding="utf-8")
    assert "BUILD_DICE_PLAYGROUND" in vite
    assert "dice-playground.html" in vite


def test_audit_backend_runs_with_browser_test_contract() -> None:
    """The isolated audit backend disables in-process auth throttling."""
    compose = AUDIT_COMPOSE.read_text(encoding="utf-8")
    assert 'TEST_ENVIRONMENT: "true"' in compose


def test_playground_specs_exist() -> None:
    """Every playground-dependent spec named by the lane guards exists."""
    for spec in PLAYGROUND_SPECS:
        assert (SPEC_DIR / spec).is_file(), f"playground spec missing: {spec}"
        assert "dice-playground" in (SPEC_DIR / spec).read_text(encoding="utf-8")


def test_default_config_excludes_playground_specs_with_regression_pointer() -> None:
    """The default config excludes playground specs and points at the lane."""
    config = DEFAULT_PLAYWRIGHT.read_text(encoding="utf-8")
    for spec in PLAYGROUND_SPECS:
        assert f"**/{spec}" in config
    assert "test:e2e:regression" in config
    assert "BUILD_DICE_PLAYGROUND=1" in config


def test_regression_lane_does_not_exclude_playground_specs() -> None:
    """The regression config keeps playground specs runnable."""
    config = REGRESSION_PLAYWRIGHT.read_text(encoding="utf-8")
    for spec in PLAYGROUND_SPECS:
        assert spec not in config


def test_ci_ui_audit_job_provisions_python_and_uploads_p0_evidence() -> None:
    """The PR ui-audit job provisions the selector python and uploads evidence."""
    workflow = yaml.safe_load(CI_WORKFLOW.read_text(encoding="utf-8"))
    job = workflow["jobs"]["ui-audit"]
    assert job["steps"][-1] == {"uses": "./.github/actions/ui-audit"}
    action = (
        ROOT / ".github" / "actions" / "ui-audit" / "action.yml"
    ).read_text(encoding="utf-8")
    assert "uv sync --locked" in action
    assert "tests/test_test_lane_unification.py" in action
    assert "pnpm run audit:ui" in action
    assert "ui-audit-p0-regression-" in action
    assert "frontend/test-results/regression/" in action
    # Absolute path: the runner spawns with cwd=frontend/, where a relative
    # ".venv/bin/python" would ENOENT.
    assert "E2E_SELECTOR_PYTHON: ${{ github.workspace }}/.venv/bin/python" in action


def test_screen_audit_runs_nightly_and_not_on_pull_requests() -> None:
    """CI keeps the action's P0 default; the scheduled workflow asks for the audit."""
    action = yaml.safe_load(
        (ROOT / ".github" / "actions" / "ui-audit" / "action.yml").read_text(encoding="utf-8")
    )
    assert action["inputs"]["suites"]["default"] == "p0"
    ci = yaml.safe_load(CI_WORKFLOW.read_text(encoding="utf-8"))
    assert "with" not in ci["jobs"]["ui-audit"]["steps"][-1]
    nightly = yaml.safe_load(
        (ROOT / ".github" / "workflows" / "e2e-chromium-regression.yml").read_text(encoding="utf-8")
    )
    assert nightly["jobs"]["rendered-audit"]["steps"][-1]["with"] == {"suites": "rendered"}

"""Lane unification guards for issue #6902.

The scheduled Chromium regression lane and the pull-request UI audit lane
must select their scope from the same canonical inventory selector, and the
devtools dice-playground page must only be served by builds that run
playground-dependent specs. These tests pin that wiring:

* both lanes resolve the P0 scope through ``scripts/e2e_regression_select.py``
  (directly, or via ``frontend/scripts/e2e-regression.mjs``), so the PR-lane
  selection artifact is byte-identical to the regression selector's output;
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
import subprocess
import sys
from pathlib import Path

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

PLAYGROUND_SPECS = (
    "issue-6044-comic-faced-solids.spec.ts",
    "issue-6046-rigid-registration.spec.ts",
    "issue-6104-die-art-layer.spec.ts",
    "issue-6792-special-face-symbols.spec.ts",
)

SHARED_SELECTION_PATH = "test-results/regression/selection.json"


def test_pr_lane_runs_p0_scope_through_the_shared_runner() -> None:
    script = RUN_UI_AUDIT.read_text(encoding="utf-8")
    assert "e2e-regression.mjs" in script
    assert "--scope p0" in script
    # The audit stack stays up for the whole script, so the specs run against
    # the same base URL the audit used rather than a second, diverging stack.
    assert "BASE_URL=\"$AUDIT_BASE_URL\"" in script


def test_regression_runner_invokes_the_shared_selector() -> None:
    runner = E2E_REGRESSION_RUNNER.read_text(encoding="utf-8")
    assert "e2e_regression_select.py" in runner
    # The default selection artifact is frontend/test-results/regression/selection.json,
    # built via path.join segments.
    assert "'test-results', 'regression', 'selection.json'" in runner


def test_nightly_workflow_invokes_the_same_selector() -> None:
    workflow = REGRESSION_WORKFLOW.read_text(encoding="utf-8")
    assert "scripts/e2e_regression_select.py" in workflow
    assert SHARED_SELECTION_PATH in workflow


def test_p0_selection_artifact_is_deterministic_and_well_formed(tmp_path: Path) -> None:
    outputs = []
    for name in ("first.json", "second.json"):
        target = tmp_path / name
        result = subprocess.run(
            [sys.executable, str(SELECTOR), "--scope", "p0", "--output", str(target)],
            capture_output=True,
            text=True,
            check=True,
        )
        assert result.returncode == 0
        outputs.append(json.loads(target.read_text(encoding="utf-8")))

    first, second = outputs
    assert first["schema"] == second["schema"] == "comic-pile.e2e-regression-selection.v1"
    assert first["scope"] == second["scope"] == "p0"
    assert first["specs"] == second["specs"]
    assert first["specs"], "p0 selection must not be empty"
    spec_dir = ROOT / "frontend" / "src" / "test"
    for spec in first["specs"]:
        assert (spec_dir / spec).is_file(), f"selected spec missing: {spec}"


def test_audit_build_emits_the_playground_page() -> None:
    script = RUN_UI_AUDIT.read_text(encoding="utf-8")
    assert "BUILD_DICE_PLAYGROUND=1" in script
    vite = VITE_CONFIG.read_text(encoding="utf-8")
    assert "BUILD_DICE_PLAYGROUND" in vite
    assert "dice-playground.html" in vite


def test_audit_backend_runs_with_browser_test_contract() -> None:
    compose = AUDIT_COMPOSE.read_text(encoding="utf-8")
    assert 'TEST_ENVIRONMENT: "true"' in compose


def test_playground_specs_exist() -> None:
    spec_dir = ROOT / "frontend" / "src" / "test"
    for spec in PLAYGROUND_SPECS:
        assert (spec_dir / spec).is_file(), f"playground spec missing: {spec}"
        assert "dice-playground" in (spec_dir / spec).read_text(encoding="utf-8")


def test_default_config_excludes_playground_specs_with_regression_pointer() -> None:
    config = DEFAULT_PLAYWRIGHT.read_text(encoding="utf-8")
    for spec in PLAYGROUND_SPECS:
        assert f"**/{spec}" in config
    assert "test:e2e:regression" in config
    assert "BUILD_DICE_PLAYGROUND=1" in config


def test_regression_lane_does_not_exclude_playground_specs() -> None:
    config = REGRESSION_PLAYWRIGHT.read_text(encoding="utf-8")
    for spec in PLAYGROUND_SPECS:
        assert spec not in config


def test_ci_ui_audit_job_provisions_python_and_uploads_p0_evidence() -> None:
    workflow = CI_WORKFLOW.read_text(encoding="utf-8")
    start = workflow.index("\n  ui-audit:")
    end = workflow.index("\n  production-runtime-migrations:")
    job = workflow[start:end]
    assert "uv sync --locked" in job
    assert "pnpm run audit:ui" in job
    assert "ui-audit-p0-regression-" in job
    assert "frontend/test-results/regression/" in job

"""Factory production-deploy recovery smoke gate.

Covers ``successful_smokes``: it must return True only when the deploy job
succeeded and both production smoke steps (Rust health + unknown-route Rust 404)
passed. The removed rejected-login probe is intentionally not required here
(#7166 closes #7116: production must not submit synthetic invalid credentials).
"""

from __future__ import annotations

import sys
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / ".github" / "scripts"
if str(SCRIPTS) not in sys.path:
    sys.path.insert(0, str(SCRIPTS))

import factory_deploy_recovery as recovery  # noqa: E402  (path inserted above)

DEPLOY_JOB = "Migrate Neon and deploy exact main SHA"
HEALTH = "Smoke production Rust health"
UNKNOWN = "Smoke production unknown API returns native Rust 404"


def _run(*, job_conclusion="success", steps=()) -> dict:
    return {
        "jobs": [
            {
                "name": DEPLOY_JOB,
                "conclusion": job_conclusion,
                "steps": [{"name": name, "conclusion": conclusion} for name, conclusion in steps],
            }
        ]
    }


def test_successful_smokes_true_when_both_probes_pass() -> None:
    """Both required smoke probes passing on a successful deploy returns True."""
    run = _run(steps=[(HEALTH, "success"), (UNKNOWN, "success")])
    assert recovery.successful_smokes(run) is True


def test_successful_smokes_fails_when_one_probe_missing() -> None:
    """A missing health smoke probe fails even on a successful deploy."""
    run = _run(steps=[(HEALTH, "success")])
    assert recovery.successful_smokes(run) is False


def test_successful_smokes_fails_when_probe_failed() -> None:
    """A failed unknown-route smoke probe fails even when health passes."""
    run = _run(steps=[(HEALTH, "success"), (UNKNOWN, "failure")])
    assert recovery.successful_smokes(run) is False


def test_successful_smokes_fails_when_deploy_job_failed() -> None:
    """A failed deploy job fails regardless of smoke probe results."""
    run = _run(job_conclusion="failure", steps=[(HEALTH, "success"), (UNKNOWN, "success")])
    assert recovery.successful_smokes(run) is False


def test_successful_smokes_fails_when_no_deploy_job() -> None:
    """A run without the deploy job fails even if unrelated steps passed."""
    run = {"jobs": [{"name": "preflight", "conclusion": "success", "steps": []}]}
    assert recovery.successful_smokes(run) is False


def test_successful_smokes_ignores_non_deploy_jobs() -> None:
    """Only the deploy job's smoke steps count; unrelated jobs are ignored."""
    run = {
        "jobs": [
            {"name": "preflight", "conclusion": "success", "steps": []},
            {
                "name": DEPLOY_JOB,
                "conclusion": "success",
                "steps": [
                    {"name": HEALTH, "conclusion": "success"},
                    {"name": UNKNOWN, "conclusion": "success"},
                ],
            },
        ]
    }
    assert recovery.successful_smokes(run) is True

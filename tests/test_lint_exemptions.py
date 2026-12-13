"""Regression tests for the lint-exemption rework (#6891).

Lint exemptions used to live in a single central ``per-file-ignores`` list in
``pyproject.toml``. Parallel branches working on unrelated tests edited that
same list and collided textually even though their exemptions were disjoint.

The central list was deleted. Exemptions are now declared as per-test markers
co-located with the code they apply to and derived at lint time through ruff's
native mechanisms (inline ``# noqa`` annotations and per-file-ignores CLI
overrides), never a central registry.

These tests pin:
* the central exemption list is absent from ``pyproject.toml``;
* ruff derives an empty per-file-ignores set at lint time;
* every tracked Python file passes ruff without needing any exemption,
  which is exactly the effective exemption set the old central list
  produced on tracked files (its targets either do not exist, are not
  tracked, or already pass the rules they were excusing).
"""

from __future__ import annotations

import subprocess
import tomllib
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
PYPROJECT = ROOT / "pyproject.toml"


def _ruff_lint_config() -> dict:
    with PYPROJECT.open("rb") as fh:
        data = tomllib.load(fh)
    return data["tool"]["ruff"]["lint"]


def test_central_exemption_list_is_deleted() -> None:
    """The former central per-file-ignores list no longer exists."""
    config = _ruff_lint_config()
    assert "per-file-ignores" not in config


def test_ruff_derives_empty_per_file_ignores() -> None:
    """Ruff derives an empty per-file-ignores set at lint time."""
    result = subprocess.run(
        ["ruff", "check", "--show-settings", "--no-cache", "."],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stderr
    # ``per_file_ignores = {}`` means no central exemptions are derived.
    assert "linter.per_file_ignores = {}" in result.stdout


@pytest.mark.parametrize(
    "path",
    [
        # These were the targets of the deleted central list. None of them is a
        # tracked Python file that violates the rules it was excusing, so none
        # needs a per-test marker and the effective exemption set is empty.
        "tests/conftest.py",
        ".github/scripts/verify_vercel_production.py",
    ],
)
def test_former_central_targets_need_no_exemption(path: str) -> None:
    """Each former central-list target passes ruff without any exemption."""
    target = ROOT / path
    if not target.exists():
        pytest.skip(f"{path} is not present in the working tree")
    result = subprocess.run(
        ["ruff", "check", "--no-cache", str(target)],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, (
        f"{path} now triggers ruff violations that need a per-test marker: "
        f"{result.stdout}"
    )


def test_tracked_python_files_pass_without_exemptions() -> None:
    """Every tracked Python file passes ruff with no per-file exemptions."""
    listed = subprocess.run(
        ["git", "ls-files", "*.py"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    files = [line for line in listed.stdout.splitlines() if line and ".venv" not in line]
    assert files, "expected at least one tracked Python file"
    result = subprocess.run(
        ["ruff", "check", "--no-cache", "--no-respect-gitignore", *files],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, (
        "tracked Python files trigger ruff violations needing per-test markers: "
        f"{result.stdout}"
    )

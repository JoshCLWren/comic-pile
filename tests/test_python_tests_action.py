"""The python-tests action runs every collected test except files another job owns.

The action passes no test paths, so pyproject testpaths stays the one list.
Each ``--ignore`` file needs a tool that only another CI job installs. This
test checks that each ignored file exists and that another action or workflow
runs it with pytest, so an ignore never hides a test from CI.
"""

from __future__ import annotations

import re
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
ACTION = ROOT / ".github" / "actions" / "python-tests" / "action.yml"


def _run_line() -> str:
    steps = yaml.safe_load(ACTION.read_text(encoding="utf-8"))["runs"]["steps"]
    runs = [step["run"] for step in steps if "pytest" in step.get("run", "")]
    assert len(runs) == 1, "python-tests must have one pytest step"
    return runs[0]


def _ignored(run: str) -> list[str]:
    return re.findall(r"--ignore=(\S+)", run)


def _other_pytest_lines() -> list[str]:
    files = [
        *(ROOT / ".github" / "actions").glob("*/action.yml"),
        *(ROOT / ".github" / "workflows").glob("*.yml"),
    ]
    lines: list[str] = []
    for path in files:
        if path == ACTION:
            continue
        lines += [
            line for line in path.read_text(encoding="utf-8").splitlines() if "pytest" in line
        ]
    return lines


def test_run_line_names_no_test_paths() -> None:
    """Only flags follow the pytest command, so testpaths decides what runs."""
    run = _run_line()
    args = run.split("pytest", 1)[1].split()
    positional = [arg for arg in args if not arg.startswith("-")]
    assert positional == [], f"python-tests must not name test paths: {positional}"


def test_each_ignored_file_runs_in_another_job() -> None:
    """An ignored file exists, and another action or workflow runs it."""
    ignored = _ignored(_run_line())
    assert ignored, "expected the files that other jobs own to be ignored"
    others = _other_pytest_lines()
    for relative in ignored:
        assert (ROOT / relative).is_file(), f"{relative} is ignored but does not exist"
        assert any(relative in line for line in others), (
            f"{relative} is ignored but no other job runs it"
        )

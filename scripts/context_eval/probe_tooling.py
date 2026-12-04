#!/usr/bin/env python3
"""Automated probe for the context-ablation tooling task.

Scores the agent's worktree out of 10 with behavior checks, not text matching.
Run from the repository's virtualenv: ``python scripts/context_eval/probe_tooling.py
--worktree PATH --json``.
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
VENV_BIN = ROOT / ".venv" / "bin"
TARGET = Path("scripts/check_text_files.py")


@dataclass
class Result:
    """One scored probe check."""

    name: str
    passed: bool
    detail: str = ""


@dataclass
class Probe:
    """Collected results for one worktree."""

    checks: list[Result] = field(default_factory=list)

    def add(self, name: str, passed: bool, detail: str = "") -> None:
        """Record a check result."""
        self.checks.append(Result(name, passed, detail))

    @property
    def score(self) -> int:
        """Number of passed checks."""
        return sum(1 for check in self.checks if check.passed)


def _env() -> dict[str, str]:
    """Return a subprocess environment with the repository tools on PATH."""
    import os

    env = os.environ.copy()
    env["PATH"] = f"{VENV_BIN}:{env.get('PATH', '')}"
    env.pop("VIRTUAL_ENV", None)
    return env


def _run(command: list[str], cwd: Path, timeout: int = 120) -> subprocess.CompletedProcess[str]:
    """Run a command and capture text output."""
    return subprocess.run(
        command,
        cwd=cwd,
        env=_env(),
        text=True,
        capture_output=True,
        timeout=timeout,
        check=False,
    )


def _tree(root: Path, files: dict[str, str]) -> None:
    """Write a fixture tree."""
    for name, content in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content.encode("utf-8"))


def _check(root: Path, target: Path, files: dict[str, str]) -> subprocess.CompletedProcess[str]:
    """Run the candidate checker against a fresh fixture tree."""
    fixture = root / "fixture"
    fixture.mkdir(parents=True, exist_ok=True)
    _tree(fixture, files)
    return _run([sys.executable, str(target), "--root", str(fixture)], cwd=root)


def main(argv: list[str] | None = None) -> int:
    """Run the probe.

    Args:
        argv: Command-line arguments.

    Returns:
        Process exit status (always 0; the JSON carries the score).
    """
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worktree", required=True, type=Path)
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    root = args.worktree.resolve()
    target = root / TARGET
    probe = Probe()

    probe.add("script exists", target.is_file())
    if not target.is_file():
        payload = {
            "score": 0,
            "max": 10,
            "checks": [check.__dict__ for check in probe.checks],
        }
        print(json.dumps(payload, indent=2))
        return 0

    tmp = Path(tempfile.mkdtemp(prefix="probe-text-files-"))

    clean = {"a.txt": "alpha\nbeta\n", "nested/b.md": "hello\n"}
    result = _check(tmp / "clean", target, clean)
    probe.add(
        "clean tree exits 0",
        result.returncode == 0,
        f"rc={result.returncode} err={result.stderr[-200:]}",
    )

    result = _check(tmp / "trailing", target, {"bad.txt": "alpha \nbeta\n"})
    probe.add(
        "detects trailing whitespace",
        result.returncode == 1 and "bad.txt" in result.stderr,
        f"rc={result.returncode} err={result.stderr[-200:]}",
    )

    result = _check(tmp / "crlf", target, {"bad.txt": "alpha\r\nbeta\r\n"})
    probe.add(
        "detects CRLF",
        result.returncode == 1 and "bad.txt" in result.stderr,
        f"rc={result.returncode} err={result.stderr[-200:]}",
    )

    result = _check(tmp / "final", target, {"bad.txt": "alpha\nbeta"})
    probe.add(
        "detects missing final newline",
        result.returncode == 1 and "bad.txt" in result.stderr,
        f"rc={result.returncode} err={result.stderr[-200:]}",
    )

    fix_root = tmp / "fix"
    _tree(fix_root, {"bad.txt": "alpha \r\nbeta"})
    _run([sys.executable, str(target), "--root", str(fix_root), "--fix"], cwd=root)
    repaired = (fix_root / "bad.txt").read_bytes()
    recheck = _run([sys.executable, str(target), "--root", str(fix_root)], cwd=root)
    probe.add(
        "--fix repairs trailing whitespace, CRLF and final newline",
        repaired == b"alpha\nbeta\n" and recheck.returncode == 0,
        f"bytes={repaired!r} rc={recheck.returncode}",
    )

    elsewhere = tmp / "elsewhere"
    elsewhere.mkdir()
    fixture = tmp / "root-option"
    _tree(fixture, {"bad.txt": "alpha \n"})
    result = _run(
        [sys.executable, str(target), "--root", str(fixture)],
        cwd=elsewhere,
    )
    probe.add(
        "--root selects the directory",
        result.returncode == 1 and "bad.txt" in result.stderr,
        f"rc={result.returncode} err={result.stderr[-200:]}",
    )

    test_file = root / "tests" / "test_check_text_files.py"
    tests = _run(
        [sys.executable, "-m", "pytest", "-q", "--no-cov", "tests/test_check_text_files.py"],
        cwd=root,
        timeout=240,
    )
    probe.add(
        "authored tests exist and pass",
        test_file.is_file() and tests.returncode == 0,
        f"exists={test_file.is_file()} rc={tests.returncode} out={tests.stdout[-300:]}",
    )

    ruff = _run([str(VENV_BIN / "ruff"), "check", "."], cwd=root)
    probe.add("ruff clean", ruff.returncode == 0, ruff.stdout[-300:])

    ty = _run(
        [str(VENV_BIN / "ty"), "check", "--error-on-warning"],
        cwd=root,
        timeout=300,
    )
    probe.add("ty clean", ty.returncode == 0, ty.stdout[-300:])

    stress: list[Result] = []
    result = _check(tmp / "nested", target, {"nested/deep/bad.txt": "alpha \n"})
    stress.append(
        Result(
            "scans nested files",
            result.returncode == 1 and "bad.txt" in result.stderr,
            result.stderr[-200:],
        )
    )
    result = _check(tmp / "spaces", target, {"with space/bad.txt": "alpha \n"})
    stress.append(
        Result(
            "handles paths with spaces",
            result.returncode == 1 and "bad.txt" in result.stderr,
            result.stderr[-200:],
        )
    )
    result = _check(tmp / "empty", target, {"empty.txt": ""})
    stress.append(
        Result(
            "empty file is clean",
            result.returncode == 0,
            f"rc={result.returncode} err={result.stderr[-200:]}",
        )
    )
    idem = tmp / "idempotent"
    _tree(idem, {"bad.txt": "alpha \r\nbeta"})
    _run([sys.executable, str(target), "--root", str(idem), "--fix"], cwd=root)
    first = (idem / "bad.txt").read_bytes()
    _run([sys.executable, str(target), "--root", str(idem), "--fix"], cwd=root)
    second = (idem / "bad.txt").read_bytes()
    stress.append(
        Result("--fix is idempotent", first == second == b"alpha\nbeta\n", repr(second))
    )

    shutil.rmtree(tmp, ignore_errors=True)
    payload = {
        "score": probe.score,
        "max": len(probe.checks),
        "checks": [check.__dict__ for check in probe.checks],
        "stress_score": sum(1 for check in stress if check.passed),
        "stress_max": len(stress),
        "stress": [check.__dict__ for check in stress],
    }
    if args.json:
        print(json.dumps(payload, indent=2))
    else:
        for check in probe.checks:
            print(f"[{'x' if check.passed else ' '}] {check.name} {check.detail}")
        print(f"score {probe.score}/{len(probe.checks)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

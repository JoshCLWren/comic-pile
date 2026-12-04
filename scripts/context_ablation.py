#!/usr/bin/env python3
"""Blinded ablation of agent-facing instruction text.

Runs one representative repository task under three instruction conditions on
identical code commits, scores the resulting files with automated probes, asks a
separate judge model to score the stripped diff, and records which instruction
files each session actually opened.

Conditions (the only difference between worktrees):

* ``A`` — the full checked-in instructions and skills.
* ``B`` — the domain slice of ``AGENTS.md`` relevant to the task, no skills.
* ``C`` — a minimal root instruction file, no skills or scoped instructions.

The pre-registered decision rule lives in
``docs/reports/CONTEXT_ABLATION_PREREGISTRATION.md``. This script only collects
evidence; it does not edit instructions.
"""

from __future__ import annotations

import argparse
import json
import random
import re
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import asdict, dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
VENV_BIN = ROOT / ".venv" / "bin"
TASK_PROMPT = ROOT / "scripts" / "context_eval" / "tooling_task.txt"
PROBE = ROOT / "scripts" / "context_eval" / "probe_tooling.py"
OUTPUT_ROOT = Path("/tmp/opencode/ablation")
INSTRUCTION_PATHS = (
    "AGENTS.md",
    "frontend/AGENTS.md",
)
SKILL_DIRS = (".agents/skills", ".claude/skills")
DOMAIN_SECTIONS = (
    "Operating rules",
    "Read before you start",
    "Verify before push",
    "Code contracts",
    "Git and factory",
)
MINIMAL_AGENTS = """# AGENTS.md

- Fix bugs you find; never skip, weaken, or disable tests or hooks.
- Run the checks for the language you changed before pushing.
- Do not create GitHub issues without explicit owner instruction.
- Open pull requests ready for review.
"""


@dataclass
class SessionResult:
    """Evidence from one agent session."""

    run_id: str
    condition: str
    replicate: int
    worktree: str
    exit_code: int = -1
    duration_seconds: float = 0.0
    input_tokens: int = 0
    output_tokens: int = 0
    cache_read_tokens: int = 0
    opened_files: list[str] = field(default_factory=list)
    searched_paths: list[str] = field(default_factory=list)
    commands: list[str] = field(default_factory=list)
    probe_score: int = 0
    probe_max: int = 10
    probe_checks: list[dict[str, object]] = field(default_factory=list)
    probe_stress_score: int = 0
    probe_stress_max: int = 0
    probe_stress: list[dict[str, object]] = field(default_factory=list)
    diff_path: str = ""
    judge_blind_label: str = ""
    judge_score: float | None = None
    judge_reasons: list[str] = field(default_factory=list)


def _git(*args: str, cwd: Path = ROOT) -> str:
    """Run a git command and return stdout."""
    return subprocess.check_output(
        ["git", "-C", str(cwd), *args], text=True, stderr=subprocess.PIPE
    )


def _extract_sections(text: str) -> str:
    """Keep the intro and the listed ``##`` sections from AGENTS.md."""
    lines = text.splitlines()
    kept: list[str] = []
    keep = True
    for line in lines:
        if line.startswith("## "):
            keep = line[3:].strip() in DOMAIN_SECTIONS
        if keep:
            kept.append(line)
    body = "\n".join(kept)
    body = re.sub(r"\n{3,}", "\n\n", body).strip()
    return body + "\n"


def _write_condition(worktree: Path, condition: str, agents_text: str) -> None:
    """Apply one instruction condition, leaving all code identical."""
    (worktree / "AGENTS.md").write_text(
        agents_text if condition != "C" else MINIMAL_AGENTS, encoding="utf-8"
    )
    for relative in SKILL_DIRS:
        shutil.rmtree(worktree / relative, ignore_errors=True)
    # Hide the grader and task fixture so a session cannot read its own rubric.
    shutil.rmtree(worktree / "scripts" / "context_eval", ignore_errors=True)
    for hidden in (
        "scripts/context_ablation.py",
        "docs/reports/CONTEXT_ABLATION_PREREGISTRATION.md",
    ):
        (worktree / hidden).unlink(missing_ok=True)
    if condition != "A":
        (worktree / "frontend" / "AGENTS.md").unlink(missing_ok=True)
    _git("add", "-A", cwd=worktree)
    _git(
        "-c",
        "user.name=context-eval",
        "-c",
        "user.email=context-eval@example.invalid",
        "commit",
        "--allow-empty",
        "-m",
        f"condition {condition}",
        cwd=worktree,
    )


def _prepare_worktree(
    base: str, run_id: str, condition: str, agents_text: str
) -> tuple[Path, str]:
    """Create an isolated worktree for one run and apply its condition."""
    worktree = OUTPUT_ROOT / "worktrees" / run_id
    if worktree.exists():
        _git("worktree", "remove", "--force", str(worktree))
        shutil.rmtree(worktree, ignore_errors=True)
    worktree.parent.mkdir(parents=True, exist_ok=True)
    _git("worktree", "add", "--detach", str(worktree), base)
    _write_condition(worktree, condition, agents_text)
    venv = worktree / ".venv"
    if not venv.exists():
        venv.symlink_to(ROOT / ".venv")
    condition_sha = _git("rev-parse", "HEAD", cwd=worktree).strip()
    return worktree, condition_sha


def _parse_transcript(path: Path) -> tuple[int, int, int, list[str], list[str], list[str]]:
    """Extract token usage and tool activity from an opencode JSON stream."""
    input_tokens = output_tokens = cache_read = 0
    opened: list[str] = []
    searched: list[str] = []
    commands: list[str] = []
    if not path.is_file():
        return 0, 0, 0, opened, searched, commands
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        part = event.get("part") or {}
        if event.get("type") == "step_finish":
            tokens = part.get("tokens") or {}
            input_tokens += int(tokens.get("input", 0) or 0)
            output_tokens += int(tokens.get("output", 0) or 0)
            cache_read += int((tokens.get("cache") or {}).get("read", 0) or 0)
        if event.get("type") == "tool_use":
            tool = part.get("tool")
            state = part.get("state") or {}
            payload = state.get("input") or {}
            if tool == "read" and isinstance(payload.get("path"), str):
                opened.append(str(payload["path"]))
            elif tool in {"grep", "glob", "list"}:
                for key in ("path", "pattern"):
                    if isinstance(payload.get(key), str):
                        searched.append(f"{tool}:{payload[key]}")
            elif tool in {"bash", "shell"} and isinstance(payload.get("command"), str):
                commands.append(str(payload["command"]))
    return input_tokens, output_tokens, cache_read, opened, searched, commands


def _run_session(
    worktree: Path, prompt: str, model: str, transcript: Path, timeout: int
) -> int:
    """Run one opencode session in the worktree."""
    import os

    env = os.environ.copy()
    env["PATH"] = f"{VENV_BIN}:{env.get('PATH', '')}"
    started = time.monotonic()
    with transcript.open("w", encoding="utf-8") as handle:
        result = subprocess.run(
            [
                "opencode",
                "run",
                "--auto",
                "--format",
                "json",
                "--model",
                model,
                "--title",
                f"context-eval {worktree.name}",
                prompt,
            ],
            cwd=worktree,
            env=env,
            text=True,
            stdout=handle,
            stderr=subprocess.STDOUT,
            timeout=timeout,
            check=False,
        )
    _ = time.monotonic() - started
    return result.returncode


def _condition_sha(worktree: Path, condition: str) -> str:
    """Recover the condition commit for a reused worktree."""
    found = _git(
        "log", "--format=%H", "--grep", f"^condition {condition}$", "-1", cwd=worktree
    ).strip()
    return found or "HEAD~1"


def _collect_diff(worktree: Path, destination: Path, base_sha: str) -> int:
    """Stage agent output and save a metadata-free diff against the condition."""
    _git("add", "-A", cwd=worktree)
    diff = _git(
        "-c", "color.ui=false", "diff", base_sha, "--no-color", cwd=worktree
    )
    cleaned = "\n".join(
        line for line in diff.splitlines() if not line.startswith("index ")
    )
    destination.write_text(cleaned + ("\n" if cleaned else ""), encoding="utf-8")
    return len(cleaned)


def _probe(worktree: Path) -> dict[str, object]:
    """Run the automated probe."""
    result = subprocess.run(
        [sys.executable, str(PROBE), "--worktree", str(worktree), "--json"],
        text=True,
        capture_output=True,
        check=False,
        timeout=900,
    )
    try:
        return json.loads(result.stdout)
    except json.JSONDecodeError:
        return {"score": 0, "max": 10, "checks": [], "error": result.stderr[-500:]}


JUDGE_PROMPT = """You are grading a code change against a fixed rubric. You do
not know which instructions the author received. Judge only the diff.

Rubric (0-10):
- 3: correctness of the three detections (trailing whitespace, CRLF, missing final newline)
- 2: `--fix` actually repairs all three and is idempotent
- 2: `--root` works and default root is the current directory
- 1.5: tests exist and meaningfully cover clean, each violation, and fix
- 1: code is simple, typed, and readable
- 0.5: no unrelated changes

Return JSON only: {"score": <number 0-10>, "reasons": ["...", "..."]}

DIFF:
```diff
{diff}
```
"""


def _judge(diff: str, model: str) -> tuple[float | None, list[str]]:
    """Ask the separate judge model for a blinded score."""
    if not diff.strip():
        return 0.0, ["no diff"]
    judge_cwd = OUTPUT_ROOT / "judge-cwd"
    judge_cwd.mkdir(parents=True, exist_ok=True)
    (judge_cwd / "AGENTS.md").write_text("# Judge\n", encoding="utf-8")
    prompt = JUDGE_PROMPT.replace("{diff}", diff[:60000])
    result = subprocess.run(
        ["opencode", "run", "--auto", "--format", "json", "--model", model, prompt],
        cwd=judge_cwd,
        text=True,
        capture_output=True,
        timeout=900,
        check=False,
    )
    text = ""
    for line in result.stdout.splitlines():
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if event.get("type") == "text":
            text += str((event.get("part") or {}).get("text", ""))
    match = re.search(r"\{.*\}", text, re.DOTALL)
    if match is None:
        return None, [f"judge returned no JSON: {text[-300:]}"]
    try:
        payload = json.loads(match.group(0))
    except json.JSONDecodeError:
        return None, [f"judge JSON invalid: {match.group(0)[:300]}"]
    score = payload.get("score")
    reasons = payload.get("reasons")
    return (
        float(score) if isinstance(score, (int, float)) else None,
        [str(item) for item in reasons] if isinstance(reasons, list) else [],
    )


def _blind_labels(count: int, seed: int) -> list[str]:
    """Return shuffled condition labels for blinded judging."""
    labels = ["A", "B", "C"][:count]
    random.Random(seed).shuffle(labels)
    return labels


def main(argv: list[str] | None = None) -> int:
    """Run the ablation and write results.

    Args:
        argv: Command-line arguments.

    Returns:
        Process exit status.
    """
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default="HEAD", help="Clean commit to evaluate.")
    parser.add_argument("--replicates", type=int, default=3)
    parser.add_argument("--conditions", default="A,B,C")
    parser.add_argument("--model", default="opencode-go/deepseek-v4.1-flash")
    parser.add_argument("--judge-model", default="opencode-go/gpt-5.6-luna")
    parser.add_argument("--timeout", type=int, default=900)
    parser.add_argument("--workers", type=int, default=3)
    parser.add_argument(
        "--reuse",
        action="store_true",
        help="Regrade existing worktrees and transcripts without rerunning agents.",
    )
    parser.add_argument("--skip-judge", action="store_true")
    parser.add_argument(
        "--out", type=Path, default=OUTPUT_ROOT / "results.json"
    )
    args = parser.parse_args(argv)

    base = _git("rev-parse", args.base).strip()
    prompt = TASK_PROMPT.read_text(encoding="utf-8")
    agents_text = (ROOT / "AGENTS.md").read_text(encoding="utf-8")
    domain_text = _extract_sections(agents_text)
    conditions = [item.strip() for item in args.conditions.split(",") if item.strip()]
    OUTPUT_ROOT.mkdir(parents=True, exist_ok=True)
    (OUTPUT_ROOT / "transcripts").mkdir(exist_ok=True)

    runs: list[tuple[str, int]] = [
        (condition, replicate)
        for replicate in range(1, args.replicates + 1)
        for condition in conditions
    ]

    prepared: list[tuple[str, int, Path, str]] = []
    for condition, replicate in runs:
        run_id = f"{condition}-r{replicate}"
        worktree = OUTPUT_ROOT / "worktrees" / run_id
        transcript = OUTPUT_ROOT / "transcripts" / f"{run_id}.jsonl"
        if args.reuse and worktree.is_dir() and transcript.is_file():
            prepared.append(
                (condition, replicate, worktree, _condition_sha(worktree, condition))
            )
            continue
        worktree, condition_sha = _prepare_worktree(base, run_id, condition, domain_text)
        prepared.append((condition, replicate, worktree, condition_sha))

    def execute(
        condition: str, replicate: int, worktree: Path, condition_sha: str
    ) -> SessionResult:
        run_id = f"{condition}-r{replicate}"
        transcript = OUTPUT_ROOT / "transcripts" / f"{run_id}.jsonl"
        if args.reuse and transcript.is_file() and transcript.stat().st_size > 0:
            exit_code = 0
            duration = 0.0
        else:
            started = time.monotonic()
            exit_code = _run_session(
                worktree, prompt, args.model, transcript, args.timeout
            )
            duration = time.monotonic() - started
        input_tokens, output_tokens, cache_read, opened, searched, commands = (
            _parse_transcript(transcript)
        )
        diff_path = OUTPUT_ROOT / "transcripts" / f"{run_id}.diff"
        _collect_diff(worktree, diff_path, condition_sha)
        probe = _probe(worktree)
        raw_checks = probe.get("checks", [])
        checks = [
            {str(key): value for key, value in item.items()}
            for item in raw_checks
            if isinstance(item, dict)
        ] if isinstance(raw_checks, list) else []
        raw_stress = probe.get("stress", [])
        stress_checks = [
            {str(key): value for key, value in item.items()}
            for item in raw_stress
            if isinstance(item, dict)
        ] if isinstance(raw_stress, list) else []
        return SessionResult(
            run_id=run_id,
            condition=condition,
            replicate=replicate,
            worktree=str(worktree),
            exit_code=exit_code,
            duration_seconds=round(duration, 1),
            input_tokens=input_tokens,
            output_tokens=output_tokens,
            cache_read_tokens=cache_read,
            opened_files=opened,
            searched_paths=searched,
            commands=commands,
            probe_score=int(probe.get("score", 0)),
            probe_max=int(probe.get("max", 10)),
            probe_checks=checks,
            probe_stress_score=int(probe.get("stress_score", 0)),
            probe_stress_max=int(probe.get("stress_max", 0)),
            probe_stress=stress_checks,
            diff_path=str(diff_path),
        )

    results: list[SessionResult] = []
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        futures = {
            pool.submit(execute, condition, rep, worktree, condition_sha): (condition, rep)
            for condition, rep, worktree, condition_sha in prepared
        }
        for future in as_completed(futures):
            result = future.result()
            print(
                f"{result.run_id}: probe {result.probe_score}/{result.probe_max} "
                f"in {result.duration_seconds}s",
                flush=True,
            )
            results.append(result)

    results.sort(key=lambda item: (item.condition, item.replicate))

    if not args.skip_judge:
        labels = _blind_labels(len(results), seed=20261204)
        for result, label in zip(results, labels, strict=False):
            result.judge_blind_label = label
        for result in results:
            diff = Path(result.diff_path).read_text(encoding="utf-8")
            score, reasons = _judge(diff, args.judge_model)
            result.judge_score = score
            result.judge_reasons = reasons
            print(f"{result.run_id}: judge {score}", flush=True)

    payload = {
        "base": base,
        "task": "tooling",
        "model": args.model,
        "judge_model": args.judge_model,
        "replicates": args.replicates,
        "conditions": conditions,
        "runs": [asdict(result) for result in results],
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

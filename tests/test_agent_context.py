"""Tests for the agent-context budget and verification-gate selector."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from scripts import agent_check, check_agent_context as context


def _write_budget(root: Path, files: dict[str, dict[str, int | str]]) -> None:
    path = root / context.BUDGET_PATH
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps({"schema": 1, "files": files}), encoding="utf-8")


def test_repository_agent_instructions_are_within_budget() -> None:
    """The checked-in instruction set passes every agent-context check."""
    assert context.collect_errors() == []


def test_budget_rejects_growth(tmp_path: Path) -> None:
    """A file over its byte or line budget fails."""
    (tmp_path / "AGENTS.md").write_text("line\n" * 6, encoding="utf-8")
    _write_budget(
        tmp_path,
        {"AGENTS.md": {"max_bytes": 10, "max_lines": 3, "role": "root"}},
    )
    budget = context.load_budget(tmp_path)
    errors = context.check_budgets(budget, tmp_path)
    assert any("bytes exceeds" in error for error in errors)
    assert any("lines exceeds" in error for error in errors)


def test_budget_rejects_malformed_configuration(tmp_path: Path) -> None:
    """A budget without a files map is not silently accepted."""
    path = tmp_path / context.BUDGET_PATH
    path.parent.mkdir(parents=True)
    path.write_text('{"schema": 1}', encoding="utf-8")
    with pytest.raises(ValueError, match="files"):
        context.load_budget(tmp_path)


def test_skill_name_must_match_directory(tmp_path: Path) -> None:
    """A renamed skill directory without front-matter updates fails."""
    skill = tmp_path / ".agents" / "skills" / "alpha" / "SKILL.md"
    skill.parent.mkdir(parents=True)
    skill.write_text(
        "---\nname: beta\ndescription: does a thing\n---\n\n# Alpha\n",
        encoding="utf-8",
    )
    _write_budget(
        tmp_path,
        {
            ".agents/skills/alpha/SKILL.md": {
                "max_bytes": 500,
                "max_lines": 10,
                "role": "skill",
            }
        },
    )
    budget = context.load_budget(tmp_path)
    errors = context.check_skills(budget, tmp_path)
    assert any("must match directory" in error for error in errors)


def test_duplicated_sentence_across_agent_files_fails(tmp_path: Path) -> None:
    """Copy-pasting one long instruction into a second file fails."""
    sentence = (
        "Always run the full repository verification suite before pushing any change "
        "and never rely on continuous integration to discover a failure."
    )
    (tmp_path / "AGENTS.md").write_text(sentence, encoding="utf-8")
    (tmp_path / "frontend").mkdir()
    (tmp_path / "frontend" / "AGENTS.md").write_text(sentence, encoding="utf-8")
    _write_budget(
        tmp_path,
        {
            "AGENTS.md": {"max_bytes": 500, "max_lines": 10, "role": "root"},
            "frontend/AGENTS.md": {
                "max_bytes": 500,
                "max_lines": 10,
                "role": "scoped",
            },
        },
    )
    budget = context.load_budget(tmp_path)
    errors = context.find_duplicated_prose(budget, tmp_path)
    assert any("duplicates a sentence" in error for error in errors)


def test_greptile_rule_copy_in_agents_md_fails(tmp_path: Path) -> None:
    """Review rules have one source: .greptile/config.json."""
    rule = (
        "Rust write paths take the per-reader queue advisory lock before any "
        "thread or issue row lock and every writer needs a concurrent DB test."
    )
    (tmp_path / ".greptile").mkdir()
    (tmp_path / ".greptile" / "config.json").write_text(
        json.dumps({"rules": [{"id": "x", "rule": rule}]}), encoding="utf-8"
    )
    (tmp_path / "AGENTS.md").write_text(rule, encoding="utf-8")
    _write_budget(
        tmp_path,
        {"AGENTS.md": {"max_bytes": 500, "max_lines": 10, "role": "root"}},
    )
    budget = context.load_budget(tmp_path)
    errors = context.find_duplicated_prose(budget, tmp_path)
    assert any(".greptile/config.json" in error for error in errors)


def test_changelog_freeze_uses_the_diff(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    """Frozen changelog edits are reported against the base revision."""

    def fake_check_output(args: list[str], **_: object) -> str:
        assert "origin/main...HEAD" in args
        return "docs/changelog.d/123.md\ndocs/API.md\n"

    monkeypatch.setattr(context.subprocess, "check_output", fake_check_output)
    errors = context.check_changelog_freeze("origin/main", tmp_path)
    assert len(errors) == 1
    assert "frozen changelog" in errors[0]


def test_changelog_freeze_is_skipped_without_a_base() -> None:
    """Local runs without a base revision do not fail."""
    assert context.check_changelog_freeze(None) == []


def test_changed_paths_select_language_gates() -> None:
    """The selector runs only the gates for the languages that changed."""
    names = {group.name for group in agent_check.groups_for(["scripts/x.py"])}
    assert names == {"shared", "python"}

    names = {group.name for group in agent_check.groups_for(["native/roll-service/src/lib.rs"])}
    assert names == {"shared", "rust"}

    names = {group.name for group in agent_check.groups_for(["frontend/src/App.tsx"])}
    assert names == {"shared", "frontend"}

    names = {group.name for group in agent_check.groups_for(["docs/API.md"])}
    assert names == {"shared"}


def test_frontend_group_runs_the_ci_anti_slop_lint() -> None:
    """TS/JS changes run the same oxlint command as the CI Anti-slop lint job (#7462)."""
    groups = {group.name: group for group in agent_check.groups_for(["frontend/src/App.tsx"])}
    assert ("pnpm", "run", "lint:anti-slop") in groups["frontend"].commands

    groups = {group.name: group for group in agent_check.groups_for(["scripts/tool.mjs"])}
    assert groups["anti-slop"].commands == (("pnpm", "run", "lint:anti-slop"),)


def test_shared_group_always_runs_the_ci_test_determinism_guard() -> None:
    """Every gate invocation runs the CI Test Determinism Guard job's guard."""
    # The CI job has no path filter, so the guard must sit in the always
    # selected shared group for every kind of change, not in a per-language
    # group. A docs-only change selects only shared, proving unconditional
    # selection; each language path confirms the guard stays in shared there.
    guard = ("python3", "scripts/check_test_determinism.py")
    for changed in (
        ["docs/README.md"],
        ["scripts/agent_check.py"],
        ["native/roll-service/src/lib.rs"],
        ["frontend/src/App.test.tsx"],
        ["scripts/tool.mjs"],
    ):
        groups = {group.name: group for group in agent_check.groups_for(changed)}
        assert guard in groups["shared"].commands
        assert all(
            guard not in group.commands
            for name, group in groups.items()
            if name != "shared"
        )


def test_classify_does_not_treat_docs_as_code() -> None:
    """Markdown changes run shared checks only."""
    assert agent_check.classify("docs/README.md") == {"docs"}


def test_dry_run_prints_selected_commands(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    """--dry-run shows the commands and executes nothing."""
    monkeypatch.setattr(agent_check, "changed_paths", lambda staged, base: ["scripts/x.py"])
    assert agent_check.main(["--dry-run"]) == 0
    output = capsys.readouterr().out
    assert "ruff" in output
    assert "ty" in output
    assert "scripts/lint.sh" in output

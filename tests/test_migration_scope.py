"""Deploy migration scope: contact production only when a migration ships (#7623)."""

from __future__ import annotations

from pathlib import Path

import pytest
import yaml

from scripts import migration_scope as scope
from scripts.release_recovery_core import RecoveryError

LIVE = "a" * 40
DEPLOY = "b" * 40
MIGRATION = "native/migrate/migrations/U1790000000__roll_tag_filters.sql"


def _compare(files: list[dict[str, str]], status: str = "ahead") -> dict[str, object]:
    return {"status": status, "files": files}


def test_no_changed_migration_files_skips_the_database() -> None:
    """A conclusive diff outside the migrations directory never contacts Neon."""
    decision = scope.decide_migration_scope(
        live_revision=LIVE,
        deploy_revision=DEPLOY,
        changed_paths=["frontend/src/app.ts", "native/roll-service/src/lib.rs"],
    )

    assert decision.migrate is False
    assert decision.reason == f"no migration files changed since {LIVE}; database not contacted"


def test_changed_migration_file_keeps_the_database_path() -> None:
    """One migration file restores today's plan-then-conditional-up path."""
    decision = scope.decide_migration_scope(
        live_revision=LIVE,
        deploy_revision=DEPLOY,
        changed_paths=["frontend/src/app.ts", MIGRATION],
    )

    assert decision.migrate is True
    assert MIGRATION in decision.reason


def test_unchanged_revision_skips_without_a_comparison() -> None:
    """A redeploy of the live revision has no migration to plan."""
    decision = scope.decide_migration_scope(
        live_revision=LIVE, deploy_revision=LIVE, changed_paths=None
    )

    assert decision.migrate is False


@pytest.mark.parametrize("live_revision", [None, "", "not-a-sha", "main"])
def test_unknown_live_revision_fails_closed(live_revision: str | None) -> None:
    """Without deployment truth the workflow keeps today's connector."""
    decision = scope.decide_migration_scope(
        live_revision=live_revision, deploy_revision=DEPLOY, changed_paths=[]
    )

    assert decision.migrate is True
    assert "failing closed" in decision.reason


def test_inconclusive_comparison_fails_closed() -> None:
    """An unavailable compare answer never skips a migration."""
    decision = scope.decide_migration_scope(
        live_revision=LIVE, deploy_revision=DEPLOY, changed_paths=None
    )

    assert decision.migrate is True
    assert "failing closed" in decision.reason


def test_compare_api_lists_changed_paths() -> None:
    """The compare API response is reduced to its changed file names."""
    seen: list[str] = []

    def fetch(url: str) -> object:
        seen.append(url)
        return _compare([{"filename": "docs/a.md"}, {"filename": MIGRATION}])

    assert scope.changed_paths_between(
        "JoshCLWren/comic-pile", LIVE, DEPLOY, request_json=fetch
    ) == ["docs/a.md", MIGRATION]
    assert seen == [
        "https://api.github.com/repos/JoshCLWren/comic-pile/compare/"
        f"{LIVE}...{DEPLOY}"
    ]


def test_compare_api_keeps_previous_filename_of_renamed_migrations() -> None:
    """A migration renamed out of the prefix still fails closed to plan/up."""
    payload = _compare(
        [
            {
                "filename": "docs/archived-migration.md",
                "previous_filename": MIGRATION,
                "status": "renamed",
            }
        ]
    )

    paths = scope.changed_paths_between(
        "JoshCLWren/comic-pile", LIVE, DEPLOY, request_json=lambda url: payload
    )
    assert paths == ["docs/archived-migration.md", MIGRATION]
    assert (
        scope.decide_migration_scope(
            live_revision=LIVE, deploy_revision=DEPLOY, changed_paths=paths
        ).migrate
        is True
    )


def test_compare_api_identical_revision_is_empty() -> None:
    """An identical comparison is a conclusive empty diff."""
    assert (
        scope.changed_paths_between(
            "JoshCLWren/comic-pile",
            LIVE,
            LIVE,
            request_json=lambda url: {"status": "identical"},
        )
        == []
    )


@pytest.mark.parametrize(
    "payload",
    [
        _compare([], status="diverged"),
        _compare([], status="behind"),
        {"status": "ahead", "files": [{"filename": f"f{index}"} for index in range(300)]},
        {"status": "ahead", "files": [{"path": "no-filename"}]},
        {"status": "ahead", "files": [{"filename": "docs/a.md", "previous_filename": 42}]},
        {"status": "ahead"},
        [],
    ],
)
def test_compare_api_inconclusive_answers_are_rejected(payload: object) -> None:
    """Divergence, truncation and malformed payloads are not proof of no change."""
    assert (
        scope.changed_paths_between(
            "JoshCLWren/comic-pile", LIVE, DEPLOY, request_json=lambda url: payload
        )
        is None
    )


def test_compare_api_failure_is_not_conclusive() -> None:
    """A transport or HTTP failure falls back to the migration path."""

    def fail(url: str) -> object:
        raise RecoveryError("GitHub API request failed: URLError")

    assert (
        scope.changed_paths_between(
            "JoshCLWren/comic-pile", LIVE, DEPLOY, request_json=fail
        )
        is None
    )


def test_cli_writes_the_skip_decision(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    """The workflow reads migrate=false only from a conclusive diff."""
    output = tmp_path / "github-output"
    output.write_text("", encoding="utf-8")
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))
    monkeypatch.setattr(
        scope,
        "_github_request",
        lambda url: _compare([{"filename": "frontend/src/app.ts"}]),
    )

    assert scope.main(
        ["--repository", "JoshCLWren/comic-pile", "--deploy-sha", DEPLOY, "--live-sha", LIVE]
    ) == 0
    assert output.read_text(encoding="utf-8") == "migrate=false\n"
    assert capsys.readouterr().out.strip() == (
        f"no migration files changed since {LIVE}; database not contacted"
    )


def test_cli_without_a_live_revision_never_calls_github(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """An unresolved alias emits migrate=true before any API request."""
    output = tmp_path / "github-output"
    output.write_text("", encoding="utf-8")
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))

    def unexpected(url: str) -> object:
        raise AssertionError(f"no comparison expected, got {url}")

    monkeypatch.setattr(scope, "_github_request", unexpected)

    assert scope.main(
        ["--repository", "JoshCLWren/comic-pile", "--deploy-sha", DEPLOY, "--live-sha", ""]
    ) == 0
    assert output.read_text(encoding="utf-8") == "migrate=true\n"


def test_deploy_workflow_gates_both_database_steps() -> None:
    """The workflow decision gates the credential fetch and the plan/up step."""
    root = Path(__file__).resolve().parents[1]
    workflow = yaml.safe_load(
        (root / ".github/workflows/deploy-production.yml").read_text(encoding="utf-8")
    )
    steps = workflow["jobs"]["deploy"]["steps"]
    decision = next(step for step in steps if step.get("id") == "migration_scope")
    assert "scripts/migration_scope.py" in str(decision["run"])
    by_name = {step["name"]: step for step in steps if "name" in step}
    gate = "steps.migration_scope.outputs.migrate == 'true'"
    for name in (
        "Get production database connection string",
        "Migrate production database before deploy",
    ):
        assert by_name[name]["if"] == gate

"""Unit tests for PostgreSQL client names (issue #7683).

Each program that connects to Postgres must identify itself with a fixed
``application_name`` so production ``pg_stat_activity`` can tell who connects.
These tests use fakes and never open a database connection.
"""

from __future__ import annotations

import sys
import types
import pytest

from pathlib import Path

from scripts import release_recovery as recovery

SCRIPTS_DIR = Path(__file__).resolve().parent.parent / "scripts"


class _Cursor:
    def __init__(self) -> None:
        self.executed: list[str] = []

    def execute(self, query: str, params: object) -> None:
        self.executed.append(query)

    def fetchall(self) -> list[tuple[object, ...]]:
        return []

    def __enter__(self) -> _Cursor:
        return self

    def __exit__(self, *exc: object) -> bool:
        return False


class _Connection:
    def __init__(self) -> None:
        self.current_cursor = _Cursor()

    def cursor(self) -> _Cursor:
        return self.current_cursor

    def __enter__(self) -> _Connection:
        return self

    def __exit__(self, *exc: object) -> bool:
        return False


def _install_fake_psycopg(monkeypatch: pytest.MonkeyPatch) -> list[dict[str, object]]:
    calls: list[dict[str, object]] = []

    def connect(dsn: str, **kwargs: object) -> _Connection:
        calls.append({"dsn": dsn, **kwargs})
        return _Connection()

    module = types.ModuleType("psycopg")
    module.__dict__["connect"] = connect
    monkeypatch.setitem(sys.modules, "psycopg", module)
    return calls


def test_release_recovery_lookups_name_the_client(monkeypatch: pytest.MonkeyPatch) -> None:
    """Both release-ledger lookups name the release-recovery client."""
    monkeypatch.setenv("RELEASE_NEON_DATABASE_URL", "postgresql://runner:secret@db.example/app")
    calls = _install_fake_psycopg(monkeypatch)

    assert recovery._lookup_existing_rows("owner/repo", [1], ["a" * 40]) == []
    assert recovery._lookup_coverage_rows("owner/repo", [1], ["a" * 40]) == []

    assert [call["application_name"] for call in calls] == [
        "comicpile-release-recovery",
        "comicpile-release-recovery",
    ]


def test_shell_clients_name_themselves_with_pgappname() -> None:
    """Every shell script that runs a libpq client exports PGAPPNAME."""
    expected = {
        "backup_postgres.sh": "comicpile-backup-postgres",
        "restore_postgres.sh": "comicpile-restore-postgres",
        "sync_cbl_catalog.sh": "comicpile-sync-cbl-catalog",
        "sync_local_to_railway.sh": "comicpile-sync-local-to-railway",
        "rollback.sh": "comicpile-rollback",
    }
    for name, application_name in expected.items():
        text = (SCRIPTS_DIR / name).read_text(encoding="utf-8")
        assert (
            f'PGAPPNAME="{application_name}"' in text
            or f"PGAPPNAME={application_name}" in text
        ), name


def test_torque_qa_mirror_engine_names_the_client() -> None:
    """The QA mirror engine sets the client name as an asyncpg server setting."""
    pytest.importorskip("sqlalchemy")
    from scripts.ops import refresh_torque_qa_mirror as mirror

    settings = mirror.engine_kwargs()["connect_args"]
    assert settings == {
        "server_settings": {"application_name": "comicpile-refresh-torque-qa-mirror"}
    }

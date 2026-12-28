"""Integration tests for the Torque QA mirror script (issue #7715).

Uses a local Postgres database. Skips when no database URL is configured.
"""

from __future__ import annotations

import os
from pathlib import Path

import pytest

pytest.importorskip("sqlalchemy")
pytest.importorskip("asyncpg")

from sqlalchemy import text
from sqlalchemy.engine import make_url
from sqlalchemy.ext.asyncio import create_async_engine

from scripts.ops import refresh_torque_qa_mirror as mirror

REPO_ROOT = Path(__file__).resolve().parents[1]
MIGRATIONS_DIR = REPO_ROOT / "native" / "migrate" / "migrations"


def _database_url() -> str | None:
    for name in ("RUST_ROLL_TEST_DATABASE_URL", "TEST_DATABASE_URL", "DATABASE_URL"):
        value = os.environ.get(name)
        if value:
            return value
    return None


def _async_url(database_url: str):
    url = make_url(database_url)
    query = dict(url.query)
    query.pop("channel_binding", None)
    sslmode = query.pop("sslmode", None)
    if sslmode is not None:
        query["ssl"] = sslmode
    elif "ssl" not in query:
        query.setdefault("ssl", "disable")
    return url.set(drivername="postgresql+asyncpg", query=query)


async def _exec(conn, sql: str, params=None):
    return await conn.execute(text(sql), params or {})


async def _scalar(conn, sql: str, params=None):
    res = await _exec(conn, sql, params)
    return res.scalar_one()


async def _apply_migrations(conn) -> None:
    # Minimal schema bootstrap for the script's tables. Use the real migrations
    # when available by running refinery is not wired here; instead apply the
    # SQL files in order if the DB is empty.
    # For CI/local test DBs that are already migrated, this is a no-op check.
    exists = await _scalar(
        conn,
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema='public' AND table_name='threads')",
    )
    if not exists:
        raise RuntimeError("Test database must be migrated before running this test")


async def _reset(conn) -> None:
    # Clean tables used by this test. Keep it narrow and ordered for FKs.
    for table in (
        "reader_history_records",
        "mapping_evidence_repairs",
        "mapping_evidence_confirmations",
        "mapping_evidence_series_confirmations",
        "mapping_evidence",
        "issue_external_identity_mappings",
        "thread_external_series_mappings",
        "catalog_commit_receipts",
        "cbl_adoption_receipts",
        "tag_assignments",
        "tags",
        "collection_exclusions",
        "custom_cbl_source_links",
        "custom_cbl_overlap_decisions",
        "custom_cbl_entries",
        "custom_cbl_lists",
        "reading_order_items",
        "reading_orders",
        "dependency_group_memberships",
        "dependency_groups",
        "thread_release_follows",
        "dependencies",
        "snapshots",
        "events",
        "issues",
        "threads",
        "account_purges",
        "users",
    ):
        exists = await _scalar(
            conn,
            "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema='public' AND table_name=:t)",
            {"t": table},
        )
        if exists:
            await conn.execute(text(f"DELETE FROM {table}"))


async def _seed(conn) -> None:
    await _exec(
        conn,
        """
        INSERT INTO users (id, username, email, password_hash, created_at)
        VALUES
          (1, 'Josh', 'josh@example.com', 'x', NOW()),
          (23199, 'torque', 'torque@example.com', 'x', NOW()),
          (2, 'other', 'other@example.com', 'x', NOW())
        ON CONFLICT (id) DO NOTHING
        """,
    )
    # 800 source threads to satisfy guard; 1 extra thread owned by other account.
    for i in range(1, 801):
        await _exec(
            conn,
            """
            INSERT INTO threads (id, title, format, issues_remaining, queue_position, status, created_at, user_id, total_issues, reading_progress)
            VALUES (:id, :title, 'comic', 0, :pos, 'active', NOW(), 1, 1, 'in_progress')
            """,
            {"id": i, "title": f"Series {i}", "pos": i},
        )
    await _exec(
        conn,
        """
        INSERT INTO threads (id, title, format, issues_remaining, queue_position, status, created_at, user_id, total_issues, reading_progress)
        VALUES (900001, 'Other series', 'comic', 0, 1, 'active', NOW(), 2, 1, 'in_progress')
        """,
    )
    for i in range(1, 801):
        await _exec(
            conn,
            """
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (:id, :tid, '1', 'unread', NOW(), 1)
            """,
            {"id": i, "tid": i},
        )
    await _exec(
        conn,
        """
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (900001, 900001, '1', 'unread', NOW(), 1)
        """,
    )
    # one list + entry
    await _exec(
        conn,
        """
        INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at)
        VALUES (1, 1, 'List 1', NOW(), NOW())
        """,
    )
    await _exec(
        conn,
        """
        INSERT INTO custom_cbl_entries (id, list_id, issue_id, position, created_at)
        VALUES (1, 1, 1, 1, NOW())
        """,
    )
    # mapping + evidence (typed table)
    await _exec(
        conn,
        """
        INSERT INTO thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 1, 999001, 'confirmed', 'manual', 1.0, NOW(), NOW())
        """,
    )
    await _exec(
        conn,
        """
        INSERT INTO issue_external_identity_mappings (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 1, 999002, 'confirmed', 'manual', 1.0, NOW(), NOW())
        """,
    )
    # mapping_evidence row for source mapping id 1
    await _exec(
        conn,
        """
        INSERT INTO mapping_evidence (issue_identity_mapping_id, source, match_method)
        VALUES (1, 'test', 'manual')
        ON CONFLICT DO NOTHING
        """,
    )


@pytest.mark.asyncio
async def test_refresh_torque_qa_mirror_parity_and_no_archive() -> None:
    """Refresh copies the QA graph and does not append reader history rows."""
    database_url = _database_url()
    if not database_url:
        pytest.skip("no test database URL configured")
    engine = create_async_engine(_async_url(database_url), pool_pre_ping=True)
    try:
        async with engine.begin() as conn:
            await _apply_migrations(conn)
            await _reset(conn)
            await _seed(conn)

        # dry run
        await mirror.run(apply=False, database_url=database_url)

        async with engine.begin() as conn:
            before_history = await _scalar(conn, "SELECT count(*) FROM reader_history_records")
            before_other = await _scalar(conn, "SELECT count(*) FROM threads WHERE user_id=2")

        await mirror.run(apply=True, database_url=database_url)

        async with engine.connect() as conn:
            await conn.exec_driver_sql("SET TRANSACTION READ ONLY")
            after_history = await _scalar(conn, "SELECT count(*) FROM reader_history_records")
            after_other = await _scalar(conn, "SELECT count(*) FROM threads WHERE user_id=2")
            src_threads = await _scalar(conn, "SELECT count(*) FROM threads WHERE user_id=1")
            qa_threads = await _scalar(conn, "SELECT count(*) FROM threads WHERE user_id=23199")
            src_issues = await _scalar(conn, "SELECT count(*) FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=1")
            qa_issues = await _scalar(conn, "SELECT count(*) FROM issues i JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199")
            src_lists = await _scalar(conn, "SELECT count(*) FROM custom_cbl_lists WHERE user_id=1")
            qa_lists = await _scalar(conn, "SELECT count(*) FROM custom_cbl_lists WHERE user_id=23199")
            src_tm = await _scalar(conn, "SELECT count(*) FROM thread_external_series_mappings m JOIN threads t ON t.id=m.thread_id WHERE t.user_id=1")
            qa_tm = await _scalar(conn, "SELECT count(*) FROM thread_external_series_mappings m JOIN threads t ON t.id=m.thread_id WHERE t.user_id=23199")
            src_im = await _scalar(conn, "SELECT count(*) FROM issue_external_identity_mappings m JOIN issues i ON i.id=m.issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=1")
            qa_im = await _scalar(conn, "SELECT count(*) FROM issue_external_identity_mappings m JOIN issues i ON i.id=m.issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199")
            src_me = await _scalar(conn, "SELECT count(*) FROM mapping_evidence me JOIN issue_external_identity_mappings m ON m.id=me.issue_identity_mapping_id JOIN issues i ON i.id=m.issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=1")
            qa_me = await _scalar(conn, "SELECT count(*) FROM mapping_evidence me JOIN issue_external_identity_mappings m ON m.id=me.issue_identity_mapping_id JOIN issues i ON i.id=m.issue_id JOIN threads t ON t.id=i.thread_id WHERE t.user_id=23199")
            await conn.rollback()

        assert after_history == before_history
        assert after_other == before_other == 1
        assert src_threads == qa_threads == 800
        assert src_issues == qa_issues == 800
        assert src_lists == qa_lists == 1
        assert src_tm == qa_tm == 1
        assert src_im == qa_im == 1
        assert src_me == qa_me == 1
    finally:
        await engine.dispose()


@pytest.mark.asyncio
async def test_refresh_torque_qa_mirror_refuses_wrong_usernames_or_small_source() -> None:
    """Refresh refuses when guardrails fail."""
    database_url = _database_url()
    if not database_url:
        pytest.skip("no test database URL configured")
    engine = create_async_engine(_async_url(database_url), pool_pre_ping=True)
    try:
        async with engine.begin() as conn:
            await _apply_migrations(conn)
            await _reset(conn)
            await _seed(conn)
            await _exec(conn, "UPDATE users SET username='nope' WHERE id=23199")
        with pytest.raises(Exception, match="unexpected source/target accounts"):
            await mirror.run(apply=True, database_url=database_url)

        async with engine.begin() as conn:
            await _reset(conn)
            await _seed(conn)
            await _exec(conn, "DELETE FROM issues WHERE thread_id > 10")
            await _exec(conn, "DELETE FROM threads WHERE id > 10 AND user_id=1")
        with pytest.raises(Exception, match="source library incomplete"):
            await mirror.run(apply=True, database_url=database_url)
    finally:
        await engine.dispose()


@pytest.mark.asyncio
async def test_refresh_torque_qa_mirror_scenario_restores_stopped_series() -> None:
    """Scenario restores a stopped series to an active QA state."""
    database_url = _database_url()
    if not database_url:
        pytest.skip("no test database URL configured")
    engine = create_async_engine(_async_url(database_url), pool_pre_ping=True)
    try:
        async with engine.begin() as conn:
            await _apply_migrations(conn)
            await _reset(conn)
            await _seed(conn)
            # mark source series 1 as stopped/excluded in source so copy includes state; then scenario restores QA copy
            await _exec(conn, "UPDATE threads SET status='active', queue_position=7 WHERE id=1 AND user_id=1")
            await _exec(conn, "INSERT INTO collection_exclusions (id, user_id, thread_id, created_at) VALUES (1, 1, 1, NOW())")
            await _exec(conn, "UPDATE threads SET status='excluded' WHERE id=1 AND user_id=1")

        await mirror.run(
            apply=True,
            database_url=database_url,
            scenario="restore-stopped-series",
            thread_title="Series 1",
        )

        async with engine.connect() as conn:
            await conn.exec_driver_sql("SET TRANSACTION READ ONLY")
            row = (await _exec(conn, "SELECT status, queue_position FROM threads WHERE user_id=23199 AND title='Series 1'")).mappings().one()
            excl = await _scalar(conn, "SELECT count(*) FROM collection_exclusions WHERE user_id=23199 AND thread_id = (SELECT id FROM threads WHERE user_id=23199 AND title='Series 1')")
            await conn.rollback()
        assert row["status"] == "active"
        assert int(row["queue_position"]) == 7
        assert excl == 0
    finally:
        await engine.dispose()

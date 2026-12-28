"""Refresh Torque QA's reading graph atomically, without creating a Neon branch.

Only the QA account is the write target; user ID 1 is used as read-only source.
Run without --apply for a read-only status report. On failure, the entire
transaction is rolled back. This does not enable Muse or alter authentication.

The SQL uses the sanctioned account-purge audit path so immutable reader history
is not archived into reader_history_records during the QA wipe.
"""

from __future__ import annotations

import argparse
import asyncio
import os
from pathlib import Path

from sqlalchemy import text
from sqlalchemy.engine import make_url
from sqlalchemy.ext.asyncio import AsyncConnection, create_async_engine

SQL_PATH = Path(__file__).with_suffix(".sql")
SOURCE_ID = 1
TARGET_ID = 23199
STATEMENT_MARKER = "-- NEXT_STATEMENT"
APPLICATION_NAME = "comicpile-refresh-torque-qa-mirror"
SCENARIOS = ("restore-stopped-series",)


def engine_kwargs() -> dict[str, object]:
    """Connection options for every engine this script creates."""
    return {"connect_args": {"server_settings": {"application_name": APPLICATION_NAME}}}


def load_statements(sql_path: Path = SQL_PATH) -> list[str]:
    """Read the reviewed, whole-transaction script without splitting SQL bodies.

    Args:
        sql_path: Checked-in SQL script, not SQL supplied by a user.

    Returns:
        Exactly the SQL statements to execute in one transaction.

    Raises:
        ValueError: The reviewed script is malformed or incomplete.
    """
    content = sql_path.read_text(encoding="utf-8")
    parts = content.split(STATEMENT_MARKER + "\n")
    statements = [part.strip() for part in parts[1:]]
    if len(statements) < 30 or not all(statements):
        raise ValueError("QA refresh SQL is incomplete; refusing to run")
    if not content.startswith("-- Authorized Torque QA-only"):
        raise ValueError("QA refresh must start with the reviewed script header")
    if not statements[0].startswith("LOCK TABLE"):
        raise ValueError("QA refresh must serialize graph writes before capturing a snapshot")
    if not any("pg_advisory_xact_lock(23199)" in s for s in statements[:3]):
        raise ValueError("QA refresh must acquire the QA advisory lock")
    if not statements[-1].startswith("DO $verify$"):
        raise ValueError("QA refresh must finish with a parity assertion")
    return statements


async def counts(connection: AsyncConnection) -> dict[str, int]:
    """Count source/QA reading objects without writing to the database.

    Args:
        connection: Active PostgreSQL async connection.

    Returns:
        Object-count labels for the two reader accounts.
    """
    result = await connection.execute(text("""
        SELECT
          (SELECT count(*) FROM threads WHERE user_id = 1) AS source_threads,
          (SELECT count(*) FROM threads WHERE user_id = 23199) AS qa_threads,
          (SELECT count(*) FROM issues i JOIN threads t ON t.id = i.thread_id
            WHERE t.user_id = 1) AS source_issues,
          (SELECT count(*) FROM issues i JOIN threads t ON t.id = i.thread_id
            WHERE t.user_id = 23199) AS qa_issues,
          (SELECT count(*) FROM custom_cbl_lists WHERE user_id = 1) AS source_lists,
          (SELECT count(*) FROM custom_cbl_lists WHERE user_id = 23199) AS qa_lists,
          (SELECT count(*) FROM thread_external_series_mappings m
            JOIN threads t ON t.id = m.thread_id WHERE t.user_id = 1) AS source_thread_mappings,
          (SELECT count(*) FROM thread_external_series_mappings m
            JOIN threads t ON t.id = m.thread_id WHERE t.user_id = 23199) AS qa_thread_mappings,
          (SELECT count(*) FROM issue_external_identity_mappings m
            JOIN issues i ON i.id = m.issue_id JOIN threads t ON t.id = i.thread_id
            WHERE t.user_id = 1) AS source_issue_mappings,
          (SELECT count(*) FROM issue_external_identity_mappings m
            JOIN issues i ON i.id = m.issue_id JOIN threads t ON t.id = i.thread_id
            WHERE t.user_id = 23199) AS qa_issue_mappings,
          (SELECT count(*) FROM mapping_evidence me
            JOIN issue_external_identity_mappings m ON m.id = me.issue_identity_mapping_id
            JOIN issues i ON i.id = m.issue_id JOIN threads t ON t.id = i.thread_id
            WHERE t.user_id = 1) AS source_mapping_evidence,
          (SELECT count(*) FROM mapping_evidence me
            JOIN issue_external_identity_mappings m ON m.id = me.issue_identity_mapping_id
            JOIN issues i ON i.id = m.issue_id JOIN threads t ON t.id = i.thread_id
            WHERE t.user_id = 23199) AS qa_mapping_evidence
    """))
    row = result.mappings().one()
    return {key: int(value) for key, value in row.items()}


async def apply_scenario(
    connection: AsyncConnection, *, scenario: str, thread_title: str | None
) -> None:
    """Apply a named post-copy QA scenario inside the active transaction."""
    if scenario == "restore-stopped-series":
        if not thread_title:
            raise ValueError("--thread-title is required for restore-stopped-series")
        row = (
            await connection.execute(
                text(
                    """
                    SELECT id, status, queue_position
                    FROM threads
                    WHERE user_id = :uid AND title = :title
                    LIMIT 1
                    """
                ),
                {"uid": TARGET_ID, "title": thread_title},
            )
        ).mappings().first()
        if row is None:
            raise ValueError(f"QA thread not found for scenario: {thread_title!r}")
        thread_id = int(row["id"])
        # Resume-like restore: remove thread-scope exclusion and reactivate.
        await connection.execute(
            text(
                """
                DELETE FROM collection_exclusions
                WHERE user_id = :uid AND thread_id = :tid
                """
            ),
            {"uid": TARGET_ID, "tid": thread_id},
        )
        await connection.execute(
            text(
                """
                UPDATE threads
                SET status = 'active',
                    queue_position = COALESCE(queue_position, 1)
                WHERE id = :tid AND user_id = :uid
                """
            ),
            {"uid": TARGET_ID, "tid": thread_id},
        )
        return
    raise ValueError(f"Unknown scenario: {scenario}")


async def run(*, apply: bool, database_url: str, scenario: str | None = None, thread_title: str | None = None) -> None:
    """Inspect or replace only the authorized Torque QA graph.

    Args:
        apply: When true, execute all reviewed statements atomically.
        database_url: Existing production database connection. Never printed.
        scenario: Optional post-copy scenario name.
        thread_title: Thread title used by some scenarios.
    """
    if scenario and scenario not in SCENARIOS:
        raise ValueError(f"Unknown scenario: {scenario}")
    if scenario and not apply:
        raise ValueError("--scenario requires --apply")
    url = make_url(database_url)
    if not url.drivername.startswith("postgresql"):
        raise ValueError("QA graph mirroring supports only PostgreSQL")
    # Neon/libpq's channel_binding parameter is not a valid asyncpg kwarg, and
    # asyncpg expects sslmode as the ``ssl`` connection option. Preserve the
    # operator's requested verification mode instead of downgrading it to
    # ``require``.
    query = dict(url.query)
    query.pop("channel_binding", None)
    sslmode = query.pop("sslmode", None)
    if sslmode is not None:
        query["ssl"] = sslmode
    elif "ssl" not in query:
        query["ssl"] = "require"
    engine = create_async_engine(
        url.set(drivername="postgresql+asyncpg", query=query), **engine_kwargs()
    )
    try:
        # Load and validate the complete script BEFORE any write transaction.
        statements = load_statements()
        if not apply:
            async with engine.connect() as connection:
                await connection.exec_driver_sql("SET TRANSACTION READ ONLY")
                current = await counts(connection)
                print("Read-only QA mirror preview:", current)
                print(f"Reviewed SQL steps: {len(statements)}; none executed")
                await connection.rollback()
            return
        async with engine.begin() as connection:
            # Every step shares one consistent source snapshot and one
            # transaction. Any exception rolls back the entire QA replacement.
            await connection.exec_driver_sql(
                "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ"
            )
            await connection.exec_driver_sql("SET LOCAL lock_timeout = '10s'")
            await connection.exec_driver_sql("SET LOCAL statement_timeout = '180s'")
            for statement in statements:
                await connection.exec_driver_sql(statement)
            # Capture the committed copy's source census from the SAME snapshot.
            expected = await counts(connection)
            if scenario:
                await apply_scenario(connection, scenario=scenario, thread_title=thread_title)
        # Postflight reads current target state; a later source rating/import
        # cannot falsely report this completed transaction as a failure.
        async with engine.connect() as connection:
            await connection.exec_driver_sql("SET TRANSACTION READ ONLY")
            current = await counts(connection)
            if any(
                current[f"qa_{kind}"] != expected[f"source_{kind}"]
                for kind in (
                    "threads",
                    "issues",
                    "lists",
                    "thread_mappings",
                    "issue_mappings",
                    "mapping_evidence",
                )
            ):
                raise RuntimeError("Committed QA graph did not pass snapshot census parity")
            if any(
                current[f"source_{kind}"] != expected[f"source_{kind}"]
                for kind in ("threads", "issues", "lists", "thread_mappings", "issue_mappings", "mapping_evidence")
            ):
                print("Source reader changed after the mirror snapshot; QA copy is committed")
            print("QA graph refreshed atomically:", current)
            if scenario:
                print(f"Scenario applied: {scenario}")
            await connection.rollback()
    finally:
        await engine.dispose()


def main() -> None:
    """Run read-only by default; --apply requires explicit CLI intent."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--apply", action="store_true",
        help="Replace ONLY Torque user 23199 reading graph with a copy of user 1",
    )
    parser.add_argument(
        "--scenario",
        choices=SCENARIOS,
        help="Optional post-copy scenario to apply (requires --apply)",
    )
    parser.add_argument(
        "--thread-title",
        help="Thread title for scenarios that target one series",
    )
    args = parser.parse_args()
    database_url = os.environ.get("DATABASE_URL")
    if not database_url:
        parser.error("DATABASE_URL must point to the existing PostgreSQL database")
    asyncio.run(
        run(
            apply=args.apply,
            database_url=database_url,
            scenario=args.scenario,
            thread_title=args.thread_title,
        )
    )


if __name__ == "__main__":
    main()

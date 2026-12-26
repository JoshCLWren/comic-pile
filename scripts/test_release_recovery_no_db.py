"""Release writer DB-contact rules (issue #7623)."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS))

import release_recovery  # noqa: E402


class ReleaseRowDecisionTests(unittest.TestCase):
    """Publish decisions must not wake the DB unless a row is written."""

    def test_no_db_connection_when_decision_is_none(self) -> None:
        """A 'none' decision publishes nothing and opens no connection."""
        opened: list[str] = []

        def connect(dsn: str):
            opened.append(dsn)
            raise AssertionError("DB must not be opened when decision is none")

        result = release_recovery.publish_release_rows(
            [],
            dsn="postgres://example",
            connect=connect,
            publish_one=lambda conn, row: None,
        )

        self.assertEqual(result, {"published": 0, "skipped": 0})
        self.assertEqual(opened, [])

    def test_n_prs_in_one_deploy_open_one_connection(self) -> None:
        """N PRs in one deploy batch publish through a single connection."""
        opened: list[str] = []
        published: list[int] = []

        class FakeConn:
            def __enter__(self):
                return self

            def __exit__(self, exc_type, exc, tb):
                return False

            def commit(self):
                return None

        def connect(dsn: str):
            opened.append(dsn)
            return FakeConn()

        def publish_one(conn, row):
            published.append(row["pr_number"])

        rows = [
            {"pr_number": 101, "merge_sha": "a" * 40},
            {"pr_number": 102, "merge_sha": "b" * 40},
            {"pr_number": 103, "merge_sha": "c" * 40},
        ]
        result = release_recovery.publish_release_rows(
            rows,
            dsn="postgres://example",
            connect=connect,
            publish_one=publish_one,
        )

        self.assertEqual(opened, ["postgres://example"])
        self.assertEqual(published, [101, 102, 103])
        self.assertEqual(result["published"], 3)


class PublicReleaseCoverageTests(unittest.TestCase):
    """Public release coverage is decided from CDN-cached API data."""

    def test_public_release_keys_extract_source_identity(self) -> None:
        """Only rows with complete source identity become coverage keys."""
        payload = {
            "releases": [
                {"id": 1, "source_pr_number": 10, "source_merge_sha": "a" * 40},
                {"id": 2, "source_pr_number": None, "source_merge_sha": None},
            ]
        }
        keys = release_recovery.published_release_keys(payload)
        self.assertIn((10, "a" * 40), keys)
        self.assertEqual(len(keys), 1)

    def test_missing_sources_uses_public_keys_not_db(self) -> None:
        """Missing-source decision uses public keys, not a DB lookup."""
        sources = [
            release_recovery.Source(
                number=10,
                merge_commit_sha="a" * 40,
                merged_at="2026-12-20T00:00:00Z",
                title="t",
            ),
            release_recovery.Source(
                number=11,
                merge_commit_sha="b" * 40,
                merged_at="2026-12-20T00:01:00Z",
                title="t",
            ),
        ]
        missing = release_recovery.missing_sources_from_keys(
            sources,
            {(10, "a" * 40)},
        )
        self.assertEqual([s.number for s in missing], [11])


if __name__ == "__main__":
    unittest.main()

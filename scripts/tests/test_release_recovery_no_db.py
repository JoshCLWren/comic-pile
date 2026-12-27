"""Release writer DB-contact rules (issue #7623)."""

from __future__ import annotations

import sys
import unittest
import urllib.parse
from datetime import UTC, datetime, timedelta
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))

import release_recovery  # noqa: E402


class RecordedSourceCoverageTests(unittest.TestCase):
    """Coverage is decided from the bounded recorded-identity window."""

    def test_recorded_source_keys_extract_identity(self) -> None:
        """Rows with complete source identity become coverage keys."""
        payload = {
            "identities": [
                {"source_pr_number": 10, "source_merge_sha": "a" * 40},
                {"source_pr_number": None, "source_merge_sha": None},
            ]
        }
        keys = release_recovery.published_release_keys(payload)
        self.assertIn((10, "a" * 40), keys)
        self.assertEqual(len(keys), 1)

    def test_missing_sources_uses_recorded_keys_not_db(self) -> None:
        """Missing-source decision uses recorded identities, not a DB lookup."""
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

    def test_bad_payload_raises_instead_of_looking_unrecorded(self) -> None:
        """A malformed response or missing identity fields raise RecoveryError."""
        for payload in (
            [],
            {},
            {"identities": "not-a-list"},
            {"identities": ["not-an-object"]},
            {"identities": [{"source_pr_number": 10}]},
            {"identities": [{"source_merge_sha": "a" * 40}]},
            {"identities": [{"source_pr_number": 0, "source_merge_sha": "a" * 40}]},
            {"identities": [{"source_pr_number": 10, "source_merge_sha": "short"}]},
        ):
            with self.subTest(payload=payload):
                with self.assertRaises(release_recovery.RecoveryError):
                    release_recovery.published_release_keys(payload)

    def test_hidden_recorded_source_is_not_selected_and_next_gap_is(self) -> None:
        """A source with a hidden row is covered; the next real gap is selected."""
        hidden_sha = "a" * 40
        gap_sha = "b" * 40
        merged = (datetime.now(UTC) - timedelta(hours=1)).isoformat().replace("+00:00", "Z")
        pulls = [
            {
                "number": 10,
                "merged_at": merged,
                "updated_at": merged,
                "merge_commit_sha": hidden_sha,
                "title": "Hidden internal change",
                "base": {"ref": "main"},
            },
            {
                "number": 11,
                "merged_at": merged,
                "updated_at": merged,
                "merge_commit_sha": gap_sha,
                "title": "Real reader change",
                "base": {"ref": "main"},
            },
        ]

        def request_json(url: str) -> object:
            parsed = urllib.parse.urlparse(url)
            if parsed.path.endswith("/pulls"):
                page = urllib.parse.parse_qs(parsed.query).get("page", ["1"])[0]
                return pulls if page == "1" else []
            raise AssertionError(url)

        summary = release_recovery.select_sources(
            "JoshCLWren/comic-pile",
            request_json=request_json,
            fetch_revision=lambda: hidden_sha,
            is_ancestor=lambda sha, live: True,
            published_keys={(10, hidden_sha)},
        )
        self.assertTrue(summary["needed"])
        self.assertEqual(summary["pr_number"], 11)
        self.assertEqual(summary["merge_sha"], gap_sha)
        self.assertEqual(
            summary["covered_sources"], [{"pr_number": 10, "merge_sha": hidden_sha}]
        )
        self.assertEqual(
            summary["missing_sources"], [{"pr_number": 11, "merge_sha": gap_sha}]
        )

    def test_fetch_raises_on_a_non_object_page(self) -> None:
        """A non-object page is an error, not an empty coverage set."""
        seen: list[str] = []

        def request_json(url: str) -> object:
            seen.append(url)
            return ["not", "an", "object"]

        with self.assertRaises(release_recovery.RecoveryError):
            release_recovery.fetch_public_release_keys(
                "https://example.test/api/v2/releases/sourceIdentities",
                repository="JoshCLWren/comic-pile",
                since="2026-12-20T00:00:00Z",
                request_json=request_json,
            )
        self.assertEqual(len(seen), 1)
        self.assertIn("repository=JoshCLWren%2Fcomic-pile", seen[0])
        self.assertIn("since=2026-12-20T00%3A00%3A00Z", seen[0])


if __name__ == "__main__":
    unittest.main()

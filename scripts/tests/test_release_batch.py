"""One deploy's stored release candidates use one database connection (#7623)."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))

import release_batch  # noqa: E402

WORKFLOW = SCRIPTS.parent / ".github" / "workflows" / "release-writer.yml"
REPOSITORY = "owner/name"


def _missing(*numbers: int) -> list[dict[str, object]]:
    return [{"pr_number": number, "merge_sha": "a" * 40} for number in numbers]


def _collect(
    out: Path, numbers: tuple[int, ...], stored: set[int], **kwargs: object
) -> tuple[list[int], int | None]:
    def download(_repository: str, _run_id: str, number: int, target: Path) -> None:
        target.mkdir(parents=True)
        (target / "candidate.json").write_text(json.dumps({"source_pr_number": number}))

    def adopt(source: Path, stage: Path, _repository: str, _number: int) -> bool:
        stage.write_text((source / "candidate.json").read_text())
        return True

    return release_batch.collect(
        REPOSITORY,
        _missing(*numbers),
        out,
        find_run=lambda _repository, number: "7" if number in stored else None,
        download=download,
        adopt=adopt,
        **kwargs,
    )


class CollectTests(unittest.TestCase):
    """Stored candidates go to the batch; the first gap goes to the writer."""

    def test_collects_stored_candidates_and_reports_first_gap(self) -> None:
        """Three stored candidates form one batch and one source is dispatched."""
        with tempfile.TemporaryDirectory() as raw:
            collected, uncovered = _collect(Path(raw), (1, 2, 3, 4, 5), {1, 3, 5})
        self.assertEqual(collected, [1, 3, 5])
        self.assertEqual(uncovered, 2)

    def test_collect_is_bounded(self) -> None:
        """Sources past the limit wait for the next recovery."""
        with tempfile.TemporaryDirectory() as raw:
            collected, uncovered = _collect(Path(raw), (1, 2, 3), {1, 2, 3}, limit=2)
        self.assertEqual(collected, [1, 2])
        self.assertIsNone(uncovered)

    def test_failed_download_is_dispatched_instead(self) -> None:
        """A download error never drops the source."""

        def download(*_args: object) -> None:
            raise OSError("network")

        with tempfile.TemporaryDirectory() as raw:
            collected, uncovered = release_batch.collect(
                REPOSITORY,
                _missing(9),
                Path(raw),
                find_run=lambda _repository, _number: "7",
                download=download,
            )
        self.assertEqual(collected, [])
        self.assertEqual(uncovered, 9)


class PrepareTests(unittest.TestCase):
    """N accepted records become one publisher input."""

    def test_writes_one_array_and_skips_a_rejected_record(self) -> None:
        """One bad candidate does not block the others."""

        def validate(record: dict[str, object], _repository: str, number: int) -> dict:
            if number == 2:
                raise ValueError("bad grounding")
            return record

        with tempfile.TemporaryDirectory() as raw:
            source = Path(raw) / "in"
            source.mkdir()
            for number in (10, 2, 3):
                (source / f"{number}.json").write_text(json.dumps({"source_pr_number": number}))
            out = Path(raw) / "batch.json"
            accepted, rejected = release_batch.prepare(
                REPOSITORY, source, out, check=lambda *_args: None, validate=validate
            )
            written = json.loads(out.read_text())
        self.assertEqual(accepted, [3, 10])
        self.assertEqual(rejected, [2])
        self.assertEqual([item["source_pr_number"] for item in written], [3, 10])

    def test_merge_that_is_not_live_is_rejected(self) -> None:
        """The deployment proof of a single writer run also guards the batch."""
        recovery = release_batch.release_recovery
        source = SimpleNamespace(merge_commit_sha="a" * 40)
        with (
            tempfile.TemporaryDirectory() as raw,
            patch.object(recovery, "_fetch_one", return_value=source),
            patch.object(
                recovery, "verify_deployed", side_effect=release_batch.RecoveryError("not live")
            ),
        ):
            (Path(raw) / "4.json").write_text("{}")
            out = Path(raw) / "out" / "batch.json"
            accepted, rejected = release_batch.prepare(
                REPOSITORY, Path(raw), out, validate=lambda record, *_args: record
            )
        self.assertEqual((accepted, rejected), ([], [4]))


class BatchWorkflowTests(unittest.TestCase):
    """The batch job opens one connection for all records."""

    def test_batch_job_fetches_one_connection_and_publishes_without_pr(self) -> None:
        """One credential fetch and one publisher call that takes the whole array."""
        text = WORKFLOW.read_text(encoding="utf-8")
        job = text.split("\n  publish_batch:\n", 1)[1].split("\n  generate:\n", 1)[0]
        self.assertEqual(job.count("/connection_uri?"), 1)
        self.assertEqual(job.count("python -m scripts.release_ledger_publish"), 1)
        publish = job.split("python -m scripts.release_ledger_publish", 1)[1]
        self.assertNotIn("--pr", publish.split("- name:", 1)[0])
        self.assertNotIn("matrix", job)
        # Nothing missing, or nothing accepted, means no database connection.
        self.assertIn("needs.recover.outputs.batch_count != '0'", job)
        self.assertIn("if: steps.prepare.outputs.count != '0'", job)
        self.assertLess(job.index("release_batch prepare"), job.index("NEON_API_KEY"))


if __name__ == "__main__":
    unittest.main()

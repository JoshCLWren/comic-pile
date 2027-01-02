"""The release publisher writes typed provenance, never the legacy JSON column."""

from __future__ import annotations

import json
import sys
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path
from types import ModuleType
from typing import Final, Self

import pytest

from scripts import release_ledger_publish as ledger

WORKFLOW: Final = Path(__file__).resolve().parents[1] / ".github/workflows/release-writer.yml"
SHA: Final = "a" * 40


class FakeLedger:
    """A connection and cursor that record every statement."""

    def __init__(
        self,
        existing: list[tuple[object, ...]] | None = None,
        unfit: list[str] | None = None,
    ) -> None:
        """Hold the rows the ledger already has and the keys that do not fit."""
        self.existing = existing or []
        self.unfit = unfit or []
        self.statements: list[tuple[str, tuple[object, ...]]] = []

    @contextmanager
    def transaction(self) -> Iterator[None]:
        """Stand in for one database transaction."""
        yield

    @contextmanager
    def cursor(self) -> Iterator[Self]:
        """Return this recorder as the cursor."""
        yield self

    def execute(self, query: str, params: tuple[object, ...]) -> Self:
        """Record one statement."""
        self.statements.append((query, params))
        return self

    def fetchall(self) -> list[tuple[object, ...]]:
        """Answer the source lookup or the unfit-key lookup."""
        if self.statements[-1][0] == ledger._UNFIT_PROVENANCE_KEYS:
            return [(key,) for key in self.unfit]
        return self.existing

    def fetchone(self) -> tuple[object, ...] | None:
        """Return the id of the inserted release."""
        return (41,)


def candidate() -> dict[str, object]:
    """A validated release candidate as the overlay publisher hands it over."""
    return {
        "source_repository": "JoshCLWren/comic-pile",
        "source_pr_number": 7,
        "source_merge_sha": SHA,
        "merged_at": "2027-01-01T00:00:00Z",
        "released_at": "2027-01-01T00:00:00Z",
        "category": "Internal",
        "title": "Internal change (PR #7)",
        "summary": "Only tests changed.",
        "visibility": "internal",
        "status": "published",
        "sort_order": 0,
        "provenance_json": {"classification": "internal", "reader_reachable": False},
    }


def test_publish_writes_typed_provenance_and_no_legacy_column() -> None:
    """A new release is inserted, then its provenance goes to the typed tables."""
    database = FakeLedger()

    assert ledger.publish_payload(database, candidate()) == "inserted"

    queries = [query for query, _ in database.statements]
    assert not any("provenance_json" in query for query in queries)
    projected = dict(database.statements)[ledger._PROJECT_PROVENANCE]
    assert projected == (41, json.dumps(candidate()["provenance_json"]))


def test_publish_reports_provenance_that_does_not_fit(
    capsys: pytest.CaptureFixture[str],
) -> None:
    """An unknown key does not block the release, and the run says it was left out."""
    database = FakeLedger(unfit=["surprise"])

    assert ledger.publish_payload(database, candidate()) == "inserted"

    assert "::warning::" in capsys.readouterr().out


def test_publish_is_a_no_op_for_the_same_source() -> None:
    """A retry finds the release and writes nothing."""
    database = FakeLedger(existing=[(41, 7, SHA)])

    assert ledger.publish_payload(database, candidate()) == "already_present"

    assert [query for query, _ in database.statements] == [ledger._SOURCE_ROWS]


def test_publish_refuses_a_source_bound_to_another_release() -> None:
    """The same PR with another merge commit is a conflict, not an update."""
    database = FakeLedger(existing=[(41, 7, "b" * 40)])

    with pytest.raises(ledger.ReleaseIdentityConflictError):
        ledger.publish_payload(database, candidate())


def test_main_runs_the_overlay_publisher_with_this_write(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """The overlay keeps its command line and validation; only the write changes."""
    overlay = ModuleType("scripts.release_neon_publish")
    seen: list[object] = []
    vars(overlay)["publish_payload"] = lambda *_args: "legacy"
    vars(overlay)["main"] = lambda: seen.append(vars(overlay)["publish_payload"]) or 0
    monkeypatch.setitem(sys.modules, "scripts.release_neon_publish", overlay)

    assert ledger.main() == 0
    assert seen == [ledger.publish_payload]


def test_workflow_publishes_only_through_this_module() -> None:
    """Both publish steps use the writer that leaves the legacy column alone."""
    text = WORKFLOW.read_text(encoding="utf-8")

    assert text.count("python -m scripts.release_ledger_publish") == 2
    assert "python -m scripts.release_neon_publish" not in text

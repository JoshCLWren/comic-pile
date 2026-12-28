"""Regression coverage for the legacy JSON column reference guard (#7656, #7660, #7657, #7662)."""

from __future__ import annotations

import importlib.util
import pathlib
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
GUARD_PATH = ROOT / "scripts" / "check_no_legacy_json_column_refs.py"
_SPEC = importlib.util.spec_from_file_location("check_no_legacy_json_column_refs", GUARD_PATH)
if _SPEC is None or _SPEC.loader is None:
    raise RuntimeError(f"cannot load the legacy JSON column guard from {GUARD_PATH}")
guard = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(guard)


class LegacyJsonColumnGuardTests(unittest.TestCase):
    """The guard catches real SQL spellings and ignores lookalikes."""

    def hits(self, source: str, suffix: str = ".rs") -> list[str]:
        """Run the guard's per-file scan over *source*."""
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / f"sample{suffix}"
            path.write_text(source, encoding="utf-8")
            return guard.file_hits(path, source)

    def test_flags_preview_json_read(self) -> None:
        """`preview::jsonb` next to its table is a legacy read."""
        hits = self.hits(
            'let sql = "SELECT preview::jsonb FROM reading_abandonment_operations '
            'WHERE id = $1";'
        )
        self.assertEqual(len(hits), 1)
        self.assertIn("reading_abandonment_operations.preview", hits[0])

    def test_flags_preview_in_insert_column_list(self) -> None:
        """`preview,` in a multi-line INSERT column list is a legacy write."""
        source = (
            'let sql = "INSERT INTO reading_abandonment_operations \\\n'
            "     (user_id, list_id, preview, created_at) \\\n"
            '     VALUES ($1, $2, $3, NOW())";'
        )
        hits = self.hits(source)
        self.assertEqual(len(hits), 1)
        self.assertIn("reading_abandonment_operations.preview", hits[0])

    def test_flags_candidate_factors_json_read(self) -> None:
        """`candidate_factors` next to `recommendation_contexts` is a legacy read."""
        hits = self.hits(
            'let sql = "SELECT candidate_factors::json FROM recommendation_contexts '
            'WHERE id = $1";'
        )
        self.assertEqual(len(hits), 1)
        self.assertIn("recommendation_contexts.candidate_factors", hits[0])

    def test_flags_candidate_factors_in_insert_column_list(self) -> None:
        """`candidate_factors,` in a recommendation_contexts insert list."""
        source = (
            'let sql = "INSERT INTO public.recommendation_contexts \\\n'
            "     (id, event_id, candidate_factors) \\\n"
            '     VALUES ($1, $2, $3::json)";'
        )
        hits = self.hits(source)
        self.assertEqual(len(hits), 1)
        self.assertIn("recommendation_contexts.candidate_factors", hits[0])

    def test_flags_candidate_factors_in_sql_file(self) -> None:
        """Non-Rust files are checked by proximity."""
        hits = self.hits(
            "ALTER TABLE recommendation_contexts DROP COLUMN candidate_factors;\n",
            suffix=".sql",
        )
        self.assertEqual(len(hits), 1)
        self.assertIn("recommendation_contexts.candidate_factors", hits[0])

    def test_allows_candidate_factors_without_the_table(self) -> None:
        """`candidate_factors` alone, or on another table, is not a legacy hit."""
        source = (
            'let sql = "SELECT candidate_factors FROM recommendation_candidates";\n'
            "let factors = candidate_factors;\n"
            'let sql = "SELECT 1 FROM recommendation_contexts WHERE id = $1";'
        )
        self.assertEqual(self.hits(source), [])

    def test_flags_release_sync_failure_columns(self) -> None:
        """Both release-sync failure columns are reported."""
        hits = self.hits(
            'let sql = "SELECT failures::text, user_failures::text '
            'FROM release_sync_runs";'
        )
        self.assertEqual(len(hits), 2)

    def test_flags_release_sync_failure_parameters(self) -> None:
        """Rust parameter lists far from the SQL are still caught."""
        hits = self.hits("let params = [\n    &failures,\n    &user_failures,\n];")
        self.assertEqual(len(hits), 1)
        self.assertIn("release sync failure parameters", hits[0])

    def test_flags_mapping_evidence_json_write_7658(self) -> None:
        """Each of the five mapping tables reports a retired evidence write."""
        for table in (
            "issue_external_identity_mappings",
            "global_comicvine_issue_mappings",
            "global_comicvine_mapping_conflicts",
            "global_comicvine_series_mappings",
            "global_cbl_definition_unresolved_references",
        ):
            with self.subTest(table=table):
                hits = self.hits(
                    f'let sql = "INSERT INTO {table} \\\n'
                    "     (id, status, evidence_json) \\\n"
                    "     VALUES ($1, $2, '{}'::jsonb)\";"
                )
                self.assertEqual(len(hits), 1)
                self.assertIn(f"{table}.evidence_json", hits[0])

    def test_flags_mapping_evidence_json_in_raw_multiline_sql_7658(self) -> None:
        """A raw multi-line SQL fixture is scanned like an escaped literal."""
        source = (
            'let fixture = r#"\n'
            "INSERT INTO issue_external_identity_mappings\n"
            "    (id, issue_id, external_identity_id, status, evidence_source, evidence_json,\n"
            "     created_at, updated_at)\n"
            "VALUES (9351, 9251, 8051, 'confirmed', 'parity', '{}'::json, NOW(), NOW());\n"
            '"#;'
        )
        hits = self.hits(source)
        self.assertEqual(len(hits), 1)
        self.assertIn("issue_external_identity_mappings.evidence_json", hits[0])

    def test_allows_typed_mapping_evidence_reads_7658(self) -> None:
        """Typed evidence reads and other tables' evidence columns pass."""
        hits = self.hits(
            'let sql = "SELECT mapping_evidence_as_json(me.id) '
            "FROM global_cbl_definition_unresolved_references ur "
            'JOIN mapping_evidence me ON me.unresolved_reference_id = ur.id";\n'
            'let other = "SELECT evidence_json FROM catalog_review_items";'
        )
        self.assertEqual(hits, [])

    def test_flags_qualified_columns_in_sql_files(self) -> None:
        """Non-Rust files are checked by proximity."""
        hits = self.hits(
            "ALTER TABLE issue_duplicate_reconciliations DROP COLUMN undo_snapshot;\n",
            suffix=".sql",
        )
        self.assertEqual(len(hits), 1)
        self.assertIn("issue_duplicate_reconciliations.undo_snapshot", hits[0])

    def test_allows_unrelated_columns_and_words(self) -> None:
        """Same-named columns on other tables and plain variables are fine."""
        source = (
            'let sql = "SELECT metadata_json FROM external_identities";\n'
            "let preview = series_for(&preview, thread);\n"
            'let name = "abandon-preview-typed";\n'
            'let sql = "SELECT kind FROM release_sync_run_failures";\n'
        )
        self.assertEqual(self.hits(source), [])

    def test_allows_preview_table_names_without_the_column(self) -> None:
        """Typed preview tables are the replacement, not a legacy reference."""
        source = (
            'let sql = "SELECT 1 FROM reading_abandonment_previews p '
            "JOIN reading_abandonment_preview_series s "
            'ON s.operation_id = p.operation_id";'
        )
        self.assertEqual(self.hits(source), [])

    def test_flags_retired_cbl_json_columns_7661(self) -> None:
        """Each retired CBL snapshot, receipt and source-link column is caught."""
        cases = {
            "custom_cbl_replacement_snapshots": "before_state_json",
            "catalog_commit_receipts": "response_json",
            "cbl_adoption_receipts": "response_json",
            "custom_cbl_source_links": "selections_json",
            "global_cbl_personal_state_snapshots": "personal_state_json",
            "global_cbl_migration_snapshots": "snapshot_json",
        }
        for table, column in cases.items():
            with self.subTest(table=table, column=column):
                hits = self.hits(
                    f'let sql = "SELECT {column}::text FROM {table} WHERE id = $1";'
                )
                self.assertEqual(len(hits), 1)
                self.assertIn(f"{table}.{column}", hits[0])


    def test_flags_snapshot_json_columns_7656(self) -> None:
        """Reading or naming a retired snapshot document is a legacy reference."""
        hits = self.hits(
            'let sql = "SELECT thread_states, session_state FROM snapshots '
            'WHERE id = $1";'
        )
        self.assertEqual(len(hits), 2)
        self.assertIn("snapshots.session_state", hits[0])
        self.assertIn("snapshots.thread_states", hits[1])

    def test_allows_snapshot_rebuild_functions_7656(self) -> None:
        """The typed rebuild functions are the replacement, not a legacy read."""
        source = (
            'let sql = "SELECT public.snapshot_thread_states_json(id) AS thread_state_doc, '
            "public.snapshot_session_state_json(id) AS session_state_doc "
            'FROM snapshots WHERE id = $1";'
        )
        self.assertEqual(self.hits(source), [])

    def test_flags_reader_history_row_data(self) -> None:
        """`row_data` next to `reader_history_records` is a legacy read."""
        hits = self.hits(
            'let sql = "SELECT row_data FROM reader_history_records '
            'WHERE id = $1";'
        )
        self.assertEqual(len(hits), 1)
        self.assertIn("reader_history_records.row_data", hits[0])

    def test_flags_reader_history_row_data_in_insert_column_list(self) -> None:
        """`row_data,` in a reader_history_records insert list."""
        source = (
            'let sql = "INSERT INTO reader_history_records \\\n'
            "     (source_table, row_data) \\\n"
            '     VALUES ($1, $2::jsonb)";'
        )
        hits = self.hits(source)
        self.assertEqual(len(hits), 1)
        self.assertIn("reader_history_records.row_data", hits[0])

    def test_flags_reader_history_events_row_data(self) -> None:
        """`row_data` next to the `reader_history_events` view is a legacy read."""
        hits = self.hits(
            'let sql = "SELECT row_data FROM reader_history_events '
            'WHERE history_id = $1";'
        )
        self.assertEqual(len(hits), 1)
        self.assertIn("reader_history_events.row_data", hits[0])

    def test_allows_reader_history_typed_reads(self) -> None:
        """The typed archive tables and the view's typed columns pass."""
        source = (
            'let sql = "SELECT id FROM reader_history_issues '
            "WHERE history_record_id = $1;\n"
            'let sql = "SELECT history_id FROM reader_history_events '
            "WHERE event_id = $1;\n"
            'let other = "SELECT row_data FROM reader_history_issues";'
        )
        self.assertEqual(self.hits(source), [])

if __name__ == "__main__":
    unittest.main()

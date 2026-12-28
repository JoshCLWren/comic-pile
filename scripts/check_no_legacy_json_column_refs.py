#!/usr/bin/env python3
"""Fail when retired JSON columns are still referenced outside migrations.

The drop contracts retire these legacy columns:
  - recommendation_contexts.candidate_factors (#7660)
  - reading_abandonment_operations.preview (#7662)
  - delivery_records.metadata_json (#7662)
  - issue_duplicate_reconciliations.details (#7662)
  - issue_duplicate_reconciliations.undo_snapshot (#7662)
  - release_sync_runs.failures (#7662)
  - release_sync_runs.user_failures (#7662)
  - snapshots.session_state (#7656)
  - snapshots.thread_states (#7656)
  - reader_history_records.row_data (#7657)
  - reader_history_events.row_data (#7657)

#7658 retires ``evidence_json`` on the five mapping tables
(issue_external_identity_mappings, global_comicvine_issue_mappings,
global_comicvine_mapping_conflicts, global_comicvine_series_mappings and
global_cbl_definition_unresolved_references). Typed ``mapping_evidence`` rows
hold that data.

Rust SQL lives in string literals, so a hit is a literal that names both a
table and one of its retired columns. That catches spellings such as
``preview::jsonb`` or ``preview,`` in an INSERT column list without failing on
unrelated uses of a common word such as ``preview`` or ``metadata_json`` on
another table. Migrations and the migration tests that pin a pre-drop schema
are historical and excluded. Non-Rust files are checked line by line.

#7661 retires the CBL snapshot, receipt and source-link JSON columns on
``custom_cbl_replacement_snapshots``, ``catalog_commit_receipts``,
``cbl_adoption_receipts``, ``custom_cbl_source_links``,
``global_cbl_personal_state_snapshots`` and
``global_cbl_migration_snapshots``; the typed tables hold that data.
"""
from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
SCAN = [ROOT / "native", ROOT / "scripts"]
SKIP_PARTS = {".git", "target", "__pycache__"}
SKIP_PREFIXES = [
    ROOT / "native" / "migrate" / "migrations",
    ROOT / "native" / "migrate" / "tests",
    ROOT / "scripts" / "tests",
]
SELF = pathlib.Path(__file__).resolve()
# Rehearses the #7650 additive migration, so it seeds the pre-drop JSON that
# migration reads. The #7661 drop PR must update this test with the columns.
SKIP_FILES = {
    ROOT / "native" / "roll-service" / "tests" / "source_link_typed_decisions_7650.rs",
}

LEGACY_COLUMNS: dict[str, tuple[str, ...]] = {
    "recommendation_contexts": ("candidate_factors",),
    "reading_abandonment_operations": ("preview",),
    "delivery_records": ("metadata_json",),
    "issue_duplicate_reconciliations": ("details", "undo_snapshot"),
    "release_sync_runs": ("failures", "user_failures"),
    "snapshots": ("session_state", "thread_states"),
    # #7658: typed `mapping_evidence` rows replace these documents.
    "issue_external_identity_mappings": ("evidence_json",),
    "global_comicvine_issue_mappings": ("evidence_json",),
    "global_comicvine_mapping_conflicts": ("evidence_json",),
    "global_comicvine_series_mappings": ("evidence_json",),
    "global_cbl_definition_unresolved_references": ("evidence_json",),
    # #7657: the typed archive tables are the only copy of the archived
    # rows; the journal's rollback JSON and the event view's rebuilt JSON
    # column are retired by the drop.
    "reader_history_records": ("row_data",),
    "reader_history_events": ("row_data",),
}

# References that sit far from their SQL statement (Rust parameter lists and
# the removed dual-write helper), so literal proximity cannot see them.
LEGACY_CODE_PATTERNS: tuple[tuple[re.Pattern[str], str], ...] = (
    (re.compile(r"\bscope_json\b"), "abandonment preview dual write"),
    (re.compile(r"&failures,\s*&user_failures"), "release sync failure parameters"),
)

# #7661: typed tables replace the CBL snapshot, receipt and source-link JSON.
LEGACY_COLUMNS.update(
    {
        "custom_cbl_replacement_snapshots": (
            "before_state_json",
            "after_state_json",
            "response_json",
            "undo_response_json",
        ),
        "catalog_commit_receipts": ("response_json",),
        "cbl_adoption_receipts": ("response_json",),
        "custom_cbl_source_links": ("selections_json", "overlap_decisions_json"),
        "global_cbl_personal_state_snapshots": (
            "personal_state_json",
            "definition_identity_sequence",
        ),
        "global_cbl_migration_snapshots": ("snapshot_json",),
    }
)

RAW_PREFIX = re.compile(r"(?:br|r)(#*)\"")
WORD_CHAR = re.compile(r"\w")
CHAR_LITERAL = re.compile(r"'(?:\\.|\\u\{[0-9A-Fa-f]+\}|[^'\\])'")
LINE_WINDOW = 12


def should_skip(path: pathlib.Path) -> bool:
    """Whether *path* is out of scope (self, build output or historical)."""
    if path == SELF or path in SKIP_FILES:
        return True
    if SKIP_PARTS.intersection(path.parts):
        return True
    return any(path.is_relative_to(prefix) for prefix in SKIP_PREFIXES)


def string_literals(text: str) -> list[tuple[int, str]]:
    """Return ``(start line, content)`` for each Rust string literal."""
    literals: list[tuple[int, str]] = []
    index = 0
    line = 1
    length = len(text)
    while index < length:
        char = text[index]
        if char == "\n":
            line += 1
            index += 1
            continue
        if text.startswith("//", index):
            end = text.find("\n", index)
            index = length if end == -1 else end
            continue
        if text.startswith("/*", index):
            end = text.find("*/", index + 2)
            index = length if end == -1 else end + 2
            continue
        raw = RAW_PREFIX.match(text, index)
        if raw and (index == 0 or not WORD_CHAR.match(text[index - 1])):
            hashes = raw.group(1)
            end = text.find('"' + hashes, raw.end())
            if end == -1:
                end = length
            content = text[raw.end():end]
            literals.append((line, content))
            line += content.count("\n")
            index = end + 1 + len(hashes)
            continue
        if char == "'":
            match = CHAR_LITERAL.match(text, index)
            if match:
                index = match.end()
                continue
        if char == '"':
            start_line = line
            buffer: list[str] = []
            cursor = index + 1
            while cursor < length:
                current = text[cursor]
                if current == "\\" and cursor + 1 < length:
                    escaped = text[cursor + 1]
                    if escaped == "\n":
                        line += 1
                    else:
                        buffer.append(escaped)
                    cursor += 2
                    continue
                if current == '"':
                    break
                if current == "\n":
                    line += 1
                buffer.append(current)
                cursor += 1
            literals.append((start_line, "".join(buffer)))
            index = cursor + 1
            continue
        index += 1
    return literals


def _column_pattern(name: str) -> re.Pattern[str]:
    return re.compile(rf"\b{re.escape(name)}\b")


def rust_hits(path: pathlib.Path, text: str) -> list[str]:
    """Hits in a Rust source file, from SQL string literals and code patterns."""
    hits: list[str] = []
    for start_line, literal in string_literals(text):
        for table, columns in LEGACY_COLUMNS.items():
            if not _column_pattern(table).search(literal):
                continue
            for column in columns:
                if _column_pattern(column).search(literal):
                    hits.append(f"{path}:{start_line}: {table}.{column}")
    for pattern, label in LEGACY_CODE_PATTERNS:
        match = pattern.search(text)
        if match:
            line = text.count("\n", 0, match.start()) + 1
            hits.append(f"{path}:{line}: {label}")
    return hits


def plain_hits(path: pathlib.Path, text: str) -> list[str]:
    """Hits in a non-Rust file, by table/column proximity on nearby lines."""
    hits: list[str] = []
    lines = text.splitlines()
    for index, line in enumerate(lines):
        for table, columns in LEGACY_COLUMNS.items():
            if not _column_pattern(table).search(line):
                continue
            window = "\n".join(
                lines[max(0, index - LINE_WINDOW): index + LINE_WINDOW + 1]
            )
            for column in columns:
                if _column_pattern(column).search(window):
                    hits.append(f"{path}:{index + 1}: {table}.{column}")
    return hits


def file_hits(path: pathlib.Path, text: str) -> list[str]:
    """All retired-column hits in one file."""
    if path.suffix == ".rs":
        return rust_hits(path, text)
    return plain_hits(path, text)


def source_files(root: pathlib.Path):
    """Files under *root* that are in scope."""
    if not root.exists():
        return
    for path in sorted(root.rglob("*")):
        if path.is_file() and not should_skip(path):
            yield path


def main() -> int:
    """Scan the repository and report any retired-column reference."""
    hits: list[str] = []
    for base in SCAN:
        for path in source_files(base):
            try:
                text = path.read_text(encoding="utf-8", errors="ignore")
            except OSError:
                continue
            hits.extend(file_hits(path, text))
    if hits:
        print("legacy JSON column references remain (#7656, #7660, #7657, #7662):", file=sys.stderr)
        for hit in hits:
            print(f"  {hit}", file=sys.stderr)
        return 1
    print("ok: no legacy JSON column references (#7656, #7660, #7657, #7662)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

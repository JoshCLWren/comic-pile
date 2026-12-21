#!/usr/bin/env python3
"""Render release-recovery step outputs and the coverage step summary.

The recovery CLI writes ``GITHUB_OUTPUT`` values and an optional markdown
coverage report. Keeping that output contract beside the CLI in its own module
holds the entrypoint inside the source-size ratchet without changing behavior.
"""

from __future__ import annotations

import json
import os
from pathlib import Path

if __package__:
    from .release_recovery_core import JsonObject, RecoveryError
else:  # `python scripts/release_recovery.py` from the repository root
    from release_recovery_core import JsonObject, RecoveryError


def _write_outputs(outputs: JsonObject) -> None:
    """Write step outputs to ``GITHUB_OUTPUT`` and mirror them to stdout.

    Args:
        outputs: Mapping of output names to values.
    """
    rendered = {
        key: json.dumps(value, separators=(",", ":"))
        if isinstance(value, (bool, list))
        else ("" if value is None else str(value))
        for key, value in outputs.items()
    }
    destination = os.getenv("GITHUB_OUTPUT", "").strip()
    if destination:
        with Path(destination).open("a", encoding="utf-8") as output:
            for key, value in rendered.items():
                output.write(f"{key}={value}\n")
    print(json.dumps(rendered, sort_keys=True))


def _write_coverage_markdown(summary: JsonObject, path: Path) -> None:
    """Write a bounded coverage report for the workflow step summary.

    Args:
        summary: Coverage summary from :func:`verify_coverage`.
        path: Destination markdown file.
    """
    lines = [
        "## Release ledger coverage",
        "",
        f"- Deployed revision: `{summary['deployed_revision']}`",
        f"- Alias revision: `{summary.get('alias_revision', summary['deployed_revision'])}`",
        f"- Content revision: `{summary.get('content_revision', summary['deployed_revision'])}`",
        f"- Window anchor: {summary['anchor'] or 'relative lookback'}",
        f"- Qualifying deployed sources: {summary['deployed_candidates']}",
        f"- Ledger rows confirmed: {summary['covered_count']}",
        f"- Still missing: {summary['missing_count']}",
    ]
    covered = summary["covered_sources"]
    missing = summary["missing_sources"]
    if not isinstance(covered, list) or not isinstance(missing, list):
        raise RecoveryError("coverage summary lacks source lists")
    for item in covered:
        if isinstance(item, dict):
            ledger = item.get("ledger_id")
            ledger_text = f", ledger id {ledger}" if ledger is not None else ""
            lines.append(
                f"- PR #{item['pr_number']}, merge SHA `{item['merge_sha']}`"
                f"{ledger_text}"
            )
    for item in missing:
        if isinstance(item, dict):
            lines.append(f"- Missing PR #{item['pr_number']}, merge SHA `{item['merge_sha']}`")
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")

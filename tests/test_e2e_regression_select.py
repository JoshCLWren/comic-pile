"""Tests for the inventory-driven Chromium regression selector (issue #1483).

The selector is the bridge between the canonical behavior inventory and the
scheduled Chromium regression run, so these tests pin its scope filtering,
fail-closed behavior on inventory drift, manifest shape, and CLI contract.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pytest
import yaml

from scripts.e2e_regression_select import (
    DEFAULT_INVENTORY,
    MANIFEST_SCHEMA,
    InventoryError,
    load_inventory,
    main,
    select_scope,
)

REPO_ROOT = Path(__file__).resolve().parents[1]
SPEC_DIR = REPO_ROOT / "frontend" / "src" / "test"
PRESPLIT_SNAPSHOT = REPO_ROOT / "tests" / "fixtures" / "e2e-behavior-inventory-presplit.json"

# Behaviors retired together with the product surface they described. The
# pre-split snapshot stays untouched, so retiring an entry is an explicit,
# reviewable act: the ID must exist in the snapshot, must be gone from the
# fragments, and every other row must still survive unchanged.
RETIRED_BEHAVIORS = {
    "CONT-001": "Reading Plan creation and parallel lanes removed with the legacy Reading Plan product (#3678)",
    "CONT-003": "Continuity Planner tablet selection UI removed with the legacy Reading Plan product (#3678)",
    "LIST-005": "Reading Plan authority relink UI removed; obsolete bridges are handled transactionally (#3678)",
    "ROLL-014": "The stage paints no backdrop of its own; the shell's one wall replaced it, see ROLL-036 (#8014)",
    "RECOVERY-003": "Duplicate reconciliation page and E2E journey removed (#7001)",
}


def _entry(
    scenario_id: str,
    priority: str,
    status: str = "covered",
    specs: list[str] | None = None,
    area: str = "roll",
    description: str = "A behavior",
) -> dict[str, Any]:
    """Build one inventory behavior mapping for fixture files."""
    entry: dict[str, Any] = {
        "id": scenario_id,
        "area": area,
        "behavior": description,
        "priority": priority,
        "status": status,
    }
    if specs is not None:
        entry["specs"] = specs
    return entry


def _write_inventory(path: Path, behaviors: list[dict[str, Any]]) -> Path:
    """Write a fixture inventory YAML file and return its path."""
    path.write_text(
        yaml.safe_dump({"behaviors": behaviors}, sort_keys=False),
        encoding="utf-8",
    )
    return path


def _touch_specs(spec_dir: Path, *names: str) -> None:
    """Create empty spec files inside ``spec_dir``."""
    spec_dir.mkdir(parents=True, exist_ok=True)
    for name in names:
        (spec_dir / name).write_text("export {}\n", encoding="utf-8")


def test_real_inventory_loads_and_selects_default_scope() -> None:
    """The shipped inventory must load and yield an executable p1-p2 selection."""
    behaviors = load_inventory(DEFAULT_INVENTORY)
    assert behaviors
    selected, skipped, specs, unmapped = select_scope(behaviors, "p1-p2", SPEC_DIR)
    assert selected
    assert all(behavior.priority in {"P1", "P2"} for behavior in selected)
    assert all(behavior.status == "covered" for behavior in selected)
    assert all(entry["status"] in {"uncovered", "blocked"} for entry in skipped)
    assert specs
    assert all((SPEC_DIR / spec).is_file() for spec in specs)
    # production-performance.spec.ts runs under its own perf config, not here.
    assert "production-performance.spec.ts" not in specs
    assert "production-performance.spec.ts" in unmapped


@pytest.mark.parametrize(
    ("scope", "expected_ids"),
    [
        ("p0", {"P0-ONLY"}),
        ("p1-p2", {"P1-ONE", "P2-TWO"}),
        ("all", {"P0-ONLY", "P1-ONE", "P2-TWO"}),
    ],
)
def test_scope_filters_priorities(
    tmp_path: Path,
    scope: str,
    expected_ids: set[str],
) -> None:
    """Each scope selects exactly the covered behaviors at its priorities."""
    _touch_specs(tmp_path / "specs", "a.spec.ts", "b.spec.ts", "c.spec.ts")
    inventory = _write_inventory(
        tmp_path / "inventory.yaml",
        [
            _entry("P0-ONLY", "P0", specs=["a.spec.ts"]),
            _entry("P1-ONE", "P1", specs=["b.spec.ts"]),
            _entry("P2-TWO", "P2", specs=["c.spec.ts"]),
        ],
    )
    behaviors = load_inventory(inventory)
    selected, _skipped, specs, _unmapped = select_scope(behaviors, scope, tmp_path / "specs")
    assert {behavior.scenario_id for behavior in selected} == expected_ids
    assert len(specs) == len(expected_ids)


def test_missing_spec_file_fails_selection(tmp_path: Path) -> None:
    """A covered behavior referencing a missing spec must fail closed."""
    inventory = _write_inventory(
        tmp_path / "inventory.yaml",
        [_entry("ROLL-001", "P1", specs=["ghost.spec.ts"])],
    )
    behaviors = load_inventory(inventory)
    with pytest.raises(InventoryError, match="missing spec ghost.spec.ts"):
        select_scope(behaviors, "p1-p2", tmp_path / "specs")


def test_covered_behavior_without_specs_fails_load(tmp_path: Path) -> None:
    """Covered status without owning specs violates the inventory contract."""
    inventory = _write_inventory(
        tmp_path / "inventory.yaml",
        [_entry("ROLL-001", "P1", status="covered", specs=None)],
    )
    with pytest.raises(InventoryError, match="lists no specs"):
        load_inventory(inventory)


def test_duplicate_scenario_ids_fail_load(tmp_path: Path) -> None:
    """Scenario IDs are ownership boundaries and must stay unique."""
    inventory = _write_inventory(
        tmp_path / "inventory.yaml",
        [
            _entry("ROLL-001", "P1", specs=["a.spec.ts"]),
            _entry("ROLL-001", "P1", specs=["a.spec.ts"]),
        ],
    )
    with pytest.raises(InventoryError, match="duplicate scenario id"):
        load_inventory(inventory)


def test_unknown_scope_fails_selection(tmp_path: Path) -> None:
    """Unknown scopes are rejected instead of silently selecting nothing."""
    _touch_specs(tmp_path / "specs", "a.spec.ts")
    inventory = _write_inventory(
        tmp_path / "inventory.yaml",
        [_entry("ROLL-001", "P1", specs=["a.spec.ts"])],
    )
    behaviors = load_inventory(inventory)
    with pytest.raises(InventoryError, match="unknown scope"):
        select_scope(behaviors, "p2", tmp_path / "specs")


def test_non_covered_behaviors_are_reported_as_skipped(tmp_path: Path) -> None:
    """Uncovered and blocked in-scope behaviors surface with an explicit reason."""
    _touch_specs(tmp_path / "specs", "a.spec.ts")
    inventory = _write_inventory(
        tmp_path / "inventory.yaml",
        [
            _entry("P1-COVERED", "P1", specs=["a.spec.ts"]),
            _entry("P1-OPEN", "P1", status="uncovered", specs=None),
            _entry("P1-BLOCKED", "P1", status="blocked", specs=None),
        ],
    )
    behaviors = load_inventory(inventory)
    _selected, skipped, _specs, _unmapped = select_scope(behaviors, "p1-p2", tmp_path / "specs")
    assert [(entry["id"], entry["status"]) for entry in skipped] == [
        ("P1-OPEN", "uncovered"),
        ("P1-BLOCKED", "blocked"),
    ]


def test_unreferenced_spec_files_are_reported_unmapped(tmp_path: Path) -> None:
    """Spec files absent from the inventory stay visible for currency work."""
    _touch_specs(tmp_path / "specs", "mapped.spec.ts", "orphan.spec.ts")
    inventory = _write_inventory(
        tmp_path / "inventory.yaml",
        [_entry("ROLL-001", "P1", specs=["mapped.spec.ts"])],
    )
    behaviors = load_inventory(inventory)
    _selected, _skipped, specs, unmapped = select_scope(
        behaviors, "p1-p2", tmp_path / "specs"
    )
    assert specs == ["mapped.spec.ts"]
    assert unmapped == ["orphan.spec.ts"]


def test_cli_writes_manifest(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    """The CLI writes a schema-tagged manifest file and exits 0."""
    _touch_specs(tmp_path / "specs", "a.spec.ts")
    inventory = _write_inventory(
        tmp_path / "inventory.yaml",
        [_entry("ROLL-001", "P1", specs=["a.spec.ts"])],
    )
    output = tmp_path / "out" / "selection.json"
    exit_code = main(
        [
            "--scope",
            "p1-p2",
            "--inventory",
            str(inventory),
            "--spec-dir",
            str(tmp_path / "specs"),
            "--output",
            str(output),
        ]
    )
    assert exit_code == 0
    manifest = json.loads(output.read_text(encoding="utf-8"))
    assert manifest["schema"] == MANIFEST_SCHEMA
    assert manifest["scope"] == "p1-p2"
    assert manifest["specs"] == ["a.spec.ts"]
    assert manifest["behaviors"][0]["id"] == "ROLL-001"
    assert "selected 1 spec files" in capsys.readouterr().out


def test_cli_returns_2_on_inventory_error(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    """Inventory contract violations exit 2 with a readable error."""
    inventory = _write_inventory(
        tmp_path / "inventory.yaml",
        [_entry("ROLL-001", "P1", status="covered", specs=None)],
    )
    exit_code = main(
        [
            "--inventory",
            str(inventory),
            "--spec-dir",
            str(tmp_path / "specs"),
        ]
    )
    assert exit_code == 2
    assert "lists no specs" in capsys.readouterr().err


def _write_fragment(directory: Path, area: str, behaviors: list[dict[str, Any]]) -> Path:
    """Write one per-area inventory fragment into ``directory``."""
    directory.mkdir(parents=True, exist_ok=True)
    return _write_inventory(directory / f"{area}.yaml", behaviors)


def test_real_inventory_is_split_into_area_fragments() -> None:
    """The canonical inventory is a directory of per-area fragments plus metadata (#6892)."""
    assert DEFAULT_INVENTORY.is_dir()
    assert (DEFAULT_INVENTORY / "_meta.yaml").is_file()
    assert not (REPO_ROOT / "docs" / "e2e-behavior-inventory.yaml").exists()
    behaviors = load_inventory(DEFAULT_INVENTORY)
    fragment_areas = {
        path.stem for path in DEFAULT_INVENTORY.glob("*.yaml") if path.name != "_meta.yaml"
    }
    assert {behavior.area for behavior in behaviors} == fragment_areas


PresplitRow = tuple[str, str, str, str, tuple[str, ...]]


def _presplit_drift(
    expected: list[PresplitRow], actual: list[PresplitRow], retired: set[str]
) -> list[str]:
    """Name every pre-split row that is missing or changed, ignoring added specs."""
    current = {row[0]: row for row in actual}
    drift: list[str] = []
    for row in expected:
        if row[0] in retired:
            continue
        live = current.get(row[0])
        if live is None:
            drift.append(f"{row[0]}: missing")
        elif live[1:4] != row[1:4]:
            drift.append(f"{row[0]}: {row[1:4]} -> {live[1:4]}")
        elif not set(row[4]) <= set(live[4]):
            drift.append(f"{row[0]}: specs {row[4]} -> {live[4]}")
    return drift


_PRESPLIT_ROW: PresplitRow = ("LIST-002", "order", "P1", "covered", ("a.spec.ts",))


@pytest.mark.parametrize(
    ("live", "drifted"),
    [
        (_PRESPLIT_ROW, False),
        (("LIST-002", "order", "P1", "covered", ("a.spec.ts", "b.spec.ts")), False),
        (("LIST-002", "order", "P1", "covered", ("b.spec.ts",)), True),
        (("LIST-002", "order", "P1", "covered", ()), True),
        (("LIST-002", "order", "P0", "covered", ("a.spec.ts",)), True),
        (("LIST-002", "order", "P1", "planned", ("a.spec.ts",)), True),
        (("LIST-002", "queue", "P1", "covered", ("a.spec.ts",)), True),
        (("LIST-009", "order", "P1", "covered", ("a.spec.ts",)), True),
    ],
)
def test_presplit_drift_allows_only_added_specs(live: PresplitRow, drifted: bool) -> None:
    """Added specs are growth. A lost spec, a changed field or a lost row is drift."""
    assert bool(_presplit_drift([_PRESPLIT_ROW], [live], set())) is drifted
    assert _presplit_drift([_PRESPLIT_ROW], [], {"LIST-002"}) == []


def test_real_inventory_matches_presplit_snapshot() -> None:
    """Fragments still contain every pre-split inventory entry (#6892 acceptance).

    The snapshot in ``tests/fixtures/e2e-behavior-inventory-presplit.json``
    was extracted mechanically from the pre-split single file at the PR
    merge-base (``git show <merge-base>:docs/e2e-behavior-inventory.yaml``):
    ``[id, area, priority, status, specs]`` for every entry plus the ``meta``
    block. Comparison is order-insensitive because fragment assembly order
    differs from the old single-file order, matching the manual proof
    semantics. Deleting or editing a whole fragment therefore fails here even
    if the remaining fragments still load. Behaviors added after the split
    (for example FEEDBACK-001 and AMBIENT-001) are legitimate inventory
    growth, not drift, so the assertion is that every pre-split row survives
    rather than that the inventory is still frozen at the split. A spec added
    to a pre-split behavior is the same growth (#7043 added
    ``cbl-relationship-actions.spec.ts`` to LIST-002): id, area, priority and
    status stay exact, and every pre-split spec must still be listed.
    Retiring a behavior whose product surface was removed is the one other
    legitimate change: it must be listed in ``RETIRED_BEHAVIORS`` with a
    reason, must still exist in the snapshot, and must be gone from the
    fragments, so a fragment cannot be deleted silently.
    ``meta.coverage_selection`` is the one documented wording difference
    (``listed here`` -> ``listed in these fragments``); it is excluded from
    the meta equality and pinned to the current wording instead.
    """
    snapshot = json.loads(PRESPLIT_SNAPSHOT.read_text(encoding="utf-8"))
    behaviors = load_inventory(DEFAULT_INVENTORY)
    actual = sorted(
        (
            behavior.scenario_id,
            behavior.area,
            behavior.priority,
            behavior.status,
            behavior.specs,
        )
        for behavior in behaviors
    )
    expected = sorted(
        (row[0], row[1], row[2], row[3], tuple(row[4])) for row in snapshot["behaviors"]
    )
    expected_ids = {row[0] for row in expected}
    assert set(RETIRED_BEHAVIORS) <= expected_ids
    assert all(reason.strip() for reason in RETIRED_BEHAVIORS.values())
    assert not set(RETIRED_BEHAVIORS) & {row[0] for row in actual}
    assert _presplit_drift(expected, actual, set(RETIRED_BEHAVIORS)) == []
    meta_document = yaml.safe_load(
        (DEFAULT_INVENTORY / "_meta.yaml").read_text(encoding="utf-8")
    )
    meta = dict(meta_document["meta"])
    excluded = snapshot["excluded_meta_fields"]["coverage_selection"]
    assert meta.pop("coverage_selection") == excluded["current"]
    assert excluded["pre_split"] != excluded["current"]
    assert meta == snapshot["meta"]


def test_fragments_assemble_in_one_inventory(tmp_path: Path) -> None:
    """Behaviors from every area fragment load as one inventory."""
    _write_fragment(tmp_path / "inv", "roll", [_entry("ROLL-001", "P1", specs=["a.spec.ts"])])
    _write_fragment(
        tmp_path / "inv",
        "queue",
        [_entry("QUEUE-001", "P0", specs=["b.spec.ts"], area="queue")],
    )
    (tmp_path / "inv" / "_meta.yaml").write_text("meta:\n  owner: test\n", encoding="utf-8")
    behaviors = load_inventory(tmp_path / "inv")
    assert sorted(behavior.scenario_id for behavior in behaviors) == ["QUEUE-001", "ROLL-001"]


def test_duplicate_ids_across_fragments_fail_load(tmp_path: Path) -> None:
    """A scenario ID stays unique across fragments, not just within one."""
    _write_fragment(tmp_path / "inv", "roll", [_entry("ROLL-001", "P1", specs=["a.spec.ts"])])
    _write_fragment(
        tmp_path / "inv",
        "queue",
        [_entry("ROLL-001", "P1", specs=["a.spec.ts"], area="queue")],
    )
    with pytest.raises(InventoryError, match="duplicate scenario id ROLL-001"):
        load_inventory(tmp_path / "inv")


def test_behavior_in_wrong_area_fragment_fails_load(tmp_path: Path) -> None:
    """Each behavior lives in the fragment named for its area."""
    _write_fragment(
        tmp_path / "inv",
        "roll",
        [_entry("QUEUE-001", "P1", specs=["a.spec.ts"], area="queue")],
    )
    with pytest.raises(InventoryError, match="move it to queue.yaml"):
        load_inventory(tmp_path / "inv")


def test_meta_fragment_with_behaviors_fails_load(tmp_path: Path) -> None:
    """``_meta.yaml`` carries metadata only."""
    _write_fragment(tmp_path / "inv", "roll", [_entry("ROLL-001", "P1", specs=["a.spec.ts"])])
    _write_inventory(
        tmp_path / "inv" / "_meta.yaml", [_entry("ROLL-002", "P1", specs=["a.spec.ts"])]
    )
    with pytest.raises(InventoryError, match="holds metadata only"):
        load_inventory(tmp_path / "inv")


def test_inventory_directory_without_fragments_fails_load(tmp_path: Path) -> None:
    """A directory with only metadata is not a usable inventory."""
    (tmp_path / "inv").mkdir()
    (tmp_path / "inv" / "_meta.yaml").write_text("meta:\n  owner: test\n", encoding="utf-8")
    with pytest.raises(InventoryError, match="holds no behavior fragments"):
        load_inventory(tmp_path / "inv")

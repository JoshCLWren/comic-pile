"""Acceptance audit for the API replacement inventory and generated contracts (#5898).

These checks pin the observable artifacts that make the replacement audit a
single source of truth: the fragment-derived burndown inventory (v2 plus the
legacy v1 and unversioned families), the native-only Vercel ingress, the
generated frontend OpenAPI/types build outputs, and the resource-route policy
guard that rejects newly introduced action-shaped v2 routes.
"""

from __future__ import annotations

import json
import subprocess
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
NATIVE_DEST = "/api/native_api.rs"
GENERATED_ARTIFACTS = (
    "frontend/src/generated/openapi.json",
    "frontend/src/generated/openapi.ts",
    "frontend/src/generated/nativeV2Client.ts",
)


def _read(relative: str) -> str:
    """Read one repository-relative UTF-8 file."""
    return (ROOT / relative).read_text(encoding="utf-8")


def _json(relative: str) -> Any:
    """Decode one repository-relative JSON document."""
    return json.loads(_read(relative))


def _is_api_src(src: object) -> bool:
    """Return whether a Vercel rewrite source matches an API request path."""
    text = str(src or "")
    return text.startswith("/api") or text.startswith("^/api")


def test_route_burndown_enumerates_every_api_family() -> None:
    """The inventory covers live v2 plus the legacy v1 and unversioned families."""
    inventory = _json("docs/api/v2-route-inventory.json")
    burndown = inventory["burndown"]
    assert burndown["generated_by"] == "scripts/generate_route_burndown.mjs"
    assert burndown["ingress_source"] == "vercel.json"

    operations = inventory["operations"]
    assert operations
    assert burndown["total_live_operations"] == len(operations)
    assert burndown["native_rust"] == sum(
        1 for operation in operations if operation["runtime"] == "native-rust"
    )
    for operation in operations:
        assert operation["path"].startswith("/api/v2/")
        assert operation["ingress_destination"].startswith("/api/")
        assert operation["burndown_status"]

    full = inventory["full_surface"]
    assert full["catch_all"] == {"src": "/api(?:/.*)?", "dest": NATIVE_DEST}
    for bucket in ("v1_operations", "unversioned_operations"):
        assert isinstance(full[bucket], list)
    summary = full["summary"]
    assert summary["v1_total"] == len(full["v1_operations"])
    assert summary["unversioned_total"] == len(full["unversioned_operations"])
    assert summary["total_python_surface"] == (
        summary["v1_total"] + summary["unversioned_total"]
    )


def test_vercel_ingress_routes_every_api_request_to_native() -> None:
    """Every explicit API rewrite and the catch-all use the single native function."""
    vercel = _json("vercel.json")
    api_routes = [route for route in vercel["routes"] if _is_api_src(route.get("src"))]
    assert api_routes
    assert all(route["dest"] == NATIVE_DEST for route in api_routes)
    catch_all = [
        {"src": route["src"], "dest": route["dest"]}
        for route in vercel["routes"]
        if route.get("src") == "/api(?:/.*)?"
    ]
    assert catch_all == [{"src": "/api(?:/.*)?", "dest": NATIVE_DEST}]


def test_route_generators_support_deterministic_freshness_checks() -> None:
    """The burndown, ingress, schema and type generators all fail when stale."""
    burndown = _read("scripts/generate_route_burndown.mjs")
    assert "args.check" in burndown
    assert "Route burndown is stale" in burndown
    for marker in ("full_surface", "v1_operations", "unversioned_operations"):
        assert marker in burndown
    assert "ingress_destination" in burndown

    for script, stale_marker in (
        ("scripts/generate_vercel_routes.mjs", "Stale Vercel ingress"),
        ("scripts/export_openapi_schema.mjs", "Generated OpenAPI schema is stale"),
        (
            "scripts/generate_openapi_types.mjs",
            "Generated TypeScript API artifacts are stale",
        ),
    ):
        source = _read(script)
        assert "--check" in source
        assert stale_marker in source

    subprocess.run(
        ["node", "scripts/generate_vercel_routes.mjs", "--check"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )


def test_generated_frontend_contracts_are_gitignored_build_outputs() -> None:
    """OpenAPI, types and the native client are produced from source, not committed."""
    artifacts = _read("scripts/generate_api_artifacts.mjs")
    export = _read("scripts/export_openapi_schema.mjs")
    types = _read("scripts/generate_openapi_types.mjs")
    client = _read("scripts/generate_native_client.mjs")

    for artifact in GENERATED_ARTIFACTS:
        assert artifact in artifacts
        ignored = subprocess.run(
            ["git", "check-ignore", "--quiet", artifact],
            cwd=ROOT,
            check=False,
        )
        assert ignored.returncode == 0, f"{artifact} must stay a build output"

    assert "v2-runtime.openapi.json" in export
    assert "same-path-runtime.openapi.json" in export
    assert "openapi-typescript@7.10.1" in types
    assert "generateNativeClient" in types
    assert GENERATED_ARTIFACTS[2] in client


def test_resource_route_policy_guard_rejects_action_shapes() -> None:
    """The fragment guard enforces owner-approved action-shaped exemptions in CI."""
    guard = _read("scripts/check_route_fragment_guard.py")
    assert "def is_action_shaped_route" in guard
    assert "def find_action_route_violations" in guard
    assert 'ACTION_EXEMPTION_REASON: Final = "action-shaped-subpath"' in guard

    baseline = _json("docs/api/v2-aip-shapes-baseline.json")
    exemptions = [
        entry
        for entry in baseline["entries"]
        if "action-shaped-subpath" in entry["reason"].split(",")
    ]
    assert exemptions
    assert all(
        isinstance(entry["owning_issue"], int) and entry["owning_issue"] > 0
        for entry in exemptions
    )

    ci = _read(".github/workflows/ci.yml")
    assert "python3 scripts/check_route_fragment_guard.py" in ci
    assert "tests/test_route_fragment_guard.py" in ci
    assert "tests/test_api_replacement_audit.py" in ci


def test_native_route_db_test_guard_is_wired_into_ci() -> None:
    """Every native route module keeps its PostgreSQL-backed HTTP test guard."""
    assert (ROOT / "scripts/check_native_route_db_tests.mjs").is_file()
    assert (ROOT / "scripts/check_native_route_db_tests.test.mjs").is_file()
    ci = _read(".github/workflows/ci.yml")
    assert "node scripts/check_native_route_db_tests.mjs" in ci


def test_roll_family_fragment_is_a_native_source() -> None:
    """The roll family is declared in its contributor-owned source fragment."""
    roll = _json("docs/api/route-fragments/roll.json")
    assert roll["family"] == "roll"
    assert roll["defaults"]["runtime"] == "native-rust"
    assert roll["operations"]
    for operation in roll["operations"]:
        assert operation["path"].startswith("/api/v2/roll/")
        assert operation["dest"] == NATIVE_DEST

"""Tests for the resource-route policy guard (#5898, slimmed in #6752).

The guard in ``scripts/check_route_fragment_guard.py`` fails PRs that add a
new action-shaped v2 route without an owner-approved exemption. The former
bot-owned-artifact policing (generated ``vercel.json``/inventory/rewrites
and the AGENTS.md burndown block, enforced for the scheduled regeneration
workflow) was deleted with that workflow in #6752; these tests pin the
remaining protection and the absence of the regeneration machinery.
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest
import yaml

from scripts import check_route_fragment_guard as guard
from scripts.check_route_fragment_guard import (
    find_action_route_violations,
    is_action_shaped_route,
    is_source_fragment,
)


ROOT = Path(__file__).resolve().parents[1]


def test_source_fragments_are_contributor_editable() -> None:
    """Family fragments are contributor-editable route sources."""
    assert is_source_fragment("docs/api/route-fragments/threads.json")
    assert is_source_fragment("docs/api/route-fragments/creators.json")
    assert not is_source_fragment("vercel.json")
    assert not is_source_fragment("docs/api/route-fragments/nested/threads.json")


def _fragment(
    *operations: tuple[str, str],
    exemptions: list[dict[str, object]] | None = None,
) -> str:
    """Render a minimal source fragment for resource-route policy tests."""
    document: dict[str, object] = {
        "operations": [
            {"method": method, "path": path} for method, path in operations
        ]
    }
    if exemptions is not None:
        document["aip_shapes_baseline"] = exemptions
    return json.dumps(document)


@pytest.mark.parametrize(
    "path",
    [
        "/api/v2/threads:checkDuplicates",
        "/api/v2/threads/{thread_id}/issues:reorder",
        "/api/v2/roll/dismissPending",
        "/api/v2/threads/{thread_id}/issues-reorder",
        "/api/v2/roll/reset",
        "/api/v2/comicvine/issues:import",
    ],
)
def test_resource_policy_rejects_new_action_shaped_routes(path: str) -> None:
    """Colon, bare-verb, and verb-suffixed additions need an exemption."""
    source = "docs/api/route-fragments/test.json"
    violations = find_action_route_violations(
        {},
        {source: _fragment(("POST", path))},
    )
    assert len(violations) == 1
    assert f"POST {path}" in violations[0]
    assert "owner-approved" in violations[0]
    assert is_action_shaped_route(path)


def test_resource_policy_accepts_resource_routes_and_preexisting_actions() -> None:
    """Nested resources are free; existing debt is not retroactively blocked."""
    source = "docs/api/route-fragments/test.json"
    existing = _fragment(("POST", "/api/v2/threads:checkDuplicates"))
    resources = _fragment(
        ("GET", "/api/v2/readingLists/{list_id}"),
        ("GET", "/api/v2/threads/{thread_id}/issues"),
        ("POST", "/api/v1/threads:reorder"),
    )
    assert find_action_route_violations({source: existing}, {source: existing}) == []
    assert find_action_route_violations({}, {source: resources}) == []


def test_resource_policy_requires_owned_action_specific_exemption() -> None:
    """An anonymous or unrelated reason cannot hide a new action."""
    source = "docs/api/route-fragments/test.json"
    path = "/api/v2/threads:checkDuplicates"

    def head(owner: object, reason: str) -> dict[str, str]:
        exemption = {
            "method": "POST",
            "path": path,
            "owning_issue": owner,
            "reason": reason,
        }
        return {source: _fragment(("POST", path), exemptions=[exemption])}

    assert find_action_route_violations({}, head(5705, "action-shaped-subpath")) == []
    for owner, reason in [
        (None, "action-shaped-subpath"),
        (0, "action-shaped-subpath"),
        (5705, "non-lowercamelcase-segment"),
    ]:
        violations = find_action_route_violations({}, head(owner, reason))
        assert len(violations) == 1


def test_resource_policy_checks_each_added_method_path_key() -> None:
    """Adding a mutating method to an existing action path is still new debt."""
    source = "docs/api/route-fragments/test.json"
    path = "/api/v2/roll/reset"
    base = {source: _fragment(("GET", path))}
    head = {source: _fragment(("GET", path), ("POST", path))}
    violations = find_action_route_violations(base, head)
    assert len(violations) == 1
    assert f"POST {path}" in violations[0]


def test_resource_policy_compares_merge_base_with_head(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """The guard reads both fragment revisions; no separate baseline file."""
    source = "docs/api/route-fragments/threads.json"
    new_action = "/api/v2/threads:checkDuplicates"
    calls: list[tuple[str, ...]] = []

    def fake_git(*args: str) -> str:
        calls.append(args)
        if args == ("merge-base", "base-tip", "head"):
            return "merge-base-sha\n"
        if args == ("ls-tree", "--name-only", "merge-base-sha", "--", source):
            return ""
        if args == ("ls-tree", "--name-only", "head", "--", source):
            return f"{source}\n"
        if args == ("show", f"head:{source}"):
            return _fragment(("POST", new_action))
        raise AssertionError(f"unexpected git call: {args}")

    monkeypatch.setattr(guard, "_git_text", fake_git)
    violations = guard._action_route_violations_for_refs(
        [source], "base-tip", "head"
    )
    assert len(violations) == 1
    assert f"POST {new_action}" in violations[0]
    assert ("merge-base", "base-tip", "head") in calls



def _ci_workflow() -> dict:
    workflow = yaml.safe_load(
        (ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
    )
    assert isinstance(workflow, dict)
    return workflow


def test_guard_is_a_job_in_ci_for_every_pull_request() -> None:
    """The guard runs inside ci.yml on every PR event, never path-filtered."""
    workflow = _ci_workflow()
    on = workflow.get("on", workflow.get(True))
    assert isinstance(on, dict)
    assert "pull_request" in on
    assert not (on["pull_request"] or {}).get("paths")
    job = workflow["jobs"]["workflow-guards"]
    assert "if" not in job
    assert "needs" not in job
    assert job["steps"][-1] == {"uses": "./.github/actions/workflow-guards"}
    text = (
        ROOT / ".github" / "actions" / "workflow-guards" / "action.yml"
    ).read_text(encoding="utf-8")
    assert "scripts/check_route_fragment_guard.py" in text
    assert "--allow-generated" not in text
    assert "automation/route-regeneration/" not in text


def test_guard_is_required_by_ci_summary() -> None:
    """Removing the guard from CI Summary must fail this test."""
    summary = _ci_workflow()["jobs"]["check-all-jobs"]
    assert summary["name"] == "CI Summary"
    assert "workflow-guards" in summary["needs"]
    assert "./.github/actions/ci-summary" in [
        step.get("uses") for step in summary["steps"]
    ]
    script = (
        ROOT / ".github" / "actions" / "ci-summary" / "action.yml"
    ).read_text(encoding="utf-8")
    assert 'inputs.workflow_guards_result }}" != "success"' in script


def test_standalone_route_debt_baselines_are_eliminated() -> None:
    """#6893: debt lives in owning fragments, not shared standalone files."""
    assert not (ROOT / "docs" / "api" / "v2-aip-shapes-baseline.json").exists()
    assert not (ROOT / "docs" / "api" / "v1-route-dispositions.json").exists()


def test_route_regeneration_workflow_is_deleted() -> None:
    """#6752: no scheduled/push route-regeneration machinery remains."""
    assert not (ROOT / ".github" / "workflows" / "regenerate-routes.yml").exists()
    assert not (ROOT / "scripts" / "resolve_route_regeneration_issue.py").exists()
    assert not (ROOT / "scripts" / "generate_route_burndown.mjs").exists()
    assert not (ROOT / "scripts" / "generate_vercel_routes.mjs").exists()
    assert not (ROOT / "docs" / "api" / "v2-route-inventory.json").exists()
    assert not (ROOT / "docs" / "api" / "route-fragments" / "vercel-rewrites.json").exists()


def test_dependabot_auto_merge_uses_squash_only_delivery() -> None:
    """Repository-level squash-only settings must not strand Dependabot PRs."""
    workflow = yaml.safe_load(
        (ROOT / ".github" / "workflows" / "dependabot-auto-merge.yml").read_text(encoding="utf-8")
    )
    script = next(
        step["run"]
        for step in workflow["jobs"]["auto-merge"]["steps"]
        if step.get("name") == "Merge only verified Dependabot heads and dispatch production"
    )
    assert "--auto --squash" in script
    assert "--auto --merge" not in script
    assert "--auto --rebase" not in script

#!/usr/bin/env python3
"""Keep the GitHub Actions policy (pull_request_target allowlist) in version control.

Source of truth: .github/actions-policies/pull-request-target.json

Modes:
  lint   offline; every workflow using pull_request_target must be covered by the
         policy, and the policy must not reference stale entries or allow triggers
         no included workflow uses.
  drift  online; the live policy (matched by name) must equal the committed file.
  apply  online; create (POST) or update (PUT) the live policy from the file.
         Matching is by policy name (see apply()).

Online modes read a token from GH_TOKEN / GITHUB_TOKEN, falling back to
`gh auth token`. Managing Actions policies needs repository administration
permission; the default Actions GITHUB_TOKEN does not carry it.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import urllib.request
from collections.abc import Callable
from pathlib import Path
from typing import TypedDict, cast

import yaml

ROOT = Path(__file__).resolve().parents[1]
POLICY_FILE = Path(".github/actions-policies/pull-request-target.json")
WORKFLOWS_DIR = Path(".github/workflows")
REPO = "JoshCLWren/comic-pile"
API_VERSION = "2026-03-10"
TARGET_EVENT = "pull_request_target"
COMPARED_FIELDS = ("enforcement", "conditions", "rules")


class WorkflowPath(TypedDict):
    """Workflow path conditions."""

    include: list[str]
    exclude: list[str]


class Conditions(TypedDict):
    """Policy conditions."""

    workflow_path: WorkflowPath


class RuleParameters(TypedDict, total=False):
    """Parameters of a restrict_action_events rule."""

    allowed_events: list[str]


class Rule(TypedDict, total=False):
    """One policy rule."""

    type: str
    parameters: RuleParameters


class Policy(TypedDict, total=False):
    """A policy as stored in the file or returned by the API (extra API fields ignored)."""

    id: int
    name: str
    enforcement: str
    conditions: Conditions
    rules: list[Rule]


class PolicyList(TypedDict):
    """The list endpoint response."""

    policies: list[Policy]


Requester = Callable[[str, str, Policy | None], object]
PAGE_SIZE = 100


def load_policy(path: Path) -> Policy:
    """Load the committed policy JSON."""
    return cast(Policy, json.loads(path.read_text()))


def workflow_events(path: Path) -> set[str]:
    """Return the trigger event names of one workflow file."""
    doc = yaml.safe_load(path.read_text())
    if not isinstance(doc, dict):
        return set()
    # YAML 1.1 parses the bare key `on` as boolean True.
    triggers = doc["on"] if "on" in doc else doc.get(True)
    if isinstance(triggers, str):
        return {triggers}
    if isinstance(triggers, list):
        return {str(t) for t in triggers}
    if isinstance(triggers, dict):
        return {str(t) for t in triggers}
    return set()


def allowed_events(policy: Policy) -> set[str]:
    """Union of allowed_events across restrict_action_events rules."""
    events: set[str] = set()
    for rule in policy.get("rules", []):
        if rule.get("type") == "restrict_action_events":
            events.update(rule.get("parameters", {}).get("allowed_events", []))
    return events


def lint(root: Path, policy_file: Path = POLICY_FILE) -> list[str]:
    """Return human-readable problems; empty means the policy covers the workflows."""
    policy = load_policy(root / policy_file)
    paths = policy["conditions"]["workflow_path"]
    excluded = set(paths["exclude"])
    included = [p for p in paths["include"] if p not in excluded]
    allowed = allowed_events(policy)
    fix = f"Update {policy_file} and apply it (python3 scripts/actions_policy_check.py apply)."
    events_by_path: dict[str, set[str]] = {}
    for wf in sorted((root / WORKFLOWS_DIR).glob("*.y*ml")):
        events_by_path[wf.relative_to(root).as_posix()] = workflow_events(wf)

    problems: list[str] = []
    for wf_path, events in events_by_path.items():
        if TARGET_EVENT in events and wf_path not in included:
            problems.append(
                f"{wf_path} triggers on {TARGET_EVENT} but is not in the Actions policy "
                f"include list. GitHub will block it. Add it (only if it runs trusted main "
                f"code, never the PR head). {fix}"
            )
    for wf_path in included:
        events = events_by_path.get(wf_path)
        if events is None:
            problems.append(
                f"Policy includes {wf_path} but that workflow file no longer exists. "
                f"Remove it from the include list. {fix}"
            )
            continue
        if TARGET_EVENT not in events:
            problems.append(
                f"Policy includes {wf_path} but it no longer uses {TARGET_EVENT}. "
                f"Remove it from the include list. {fix}"
            )
        extra = sorted(events - allowed)
        if extra:
            problems.append(
                f"{wf_path} uses trigger(s) {', '.join(extra)} not in the policy's "
                f"allowed_events; GitHub will block those runs. Add them to allowed_events. {fix}"
            )
    if not problems:
        # Only meaningful once every include entry resolves to a live workflow.
        used = set().union(*(events_by_path[p] for p in included)) if included else set()
        unused = sorted(allowed - used)
        if unused:
            problems.append(
                f"allowed_events lists {', '.join(unused)} but no included workflow uses "
                f"them, so the policy is looser than needed. Remove them. {fix}"
            )
    return problems


def normalize(policy: Policy) -> dict[str, object]:
    """Reduce a policy to the compared fields with order-insensitive sets sorted."""
    out = cast(
        dict[str, object], json.loads(json.dumps({k: policy.get(k) for k in COMPARED_FIELDS}))
    )
    wf = cast(Policy, out).get("conditions", {}).get("workflow_path")
    if wf is not None:
        for key in ("include", "exclude"):
            wf[key] = sorted(wf.get(key) or [])
    for rule in cast(Policy, out).get("rules") or []:
        params = rule.get("parameters") or {}
        if "allowed_events" in params:
            params["allowed_events"] = sorted(params["allowed_events"])
    return out


def list_policies(requester: Requester, repo: str) -> list[Policy]:
    """Return every policy, following pagination."""
    found: list[Policy] = []
    page = 1
    while True:
        endpoint = f"repos/{repo}/actions/policies?per_page={PAGE_SIZE}&page={page}"
        batch = cast(PolicyList, requester("GET", endpoint, None))["policies"]
        found.extend(batch)
        if len(batch) < PAGE_SIZE:
            return found
        page += 1


def get_policy(requester: Requester, repo: str, policy_id: int) -> Policy:
    """Fetch one policy in full (the list omits conditions and rules)."""
    return cast(Policy, requester("GET", f"repos/{repo}/actions/policies/{policy_id}", None))


def find_live(requester: Requester, repo: str, name: str) -> Policy | None:
    """Fetch the live policy with this name."""
    for item in list_policies(requester, repo):
        if item.get("name") == name:
            return get_policy(requester, repo, item["id"])
    return None


def drift(requester: Requester, repo: str, policy_file: Path, policy: Policy) -> list[str]:
    """Return drift problems between the committed file and the live policy."""
    live = find_live(requester, repo, policy["name"])
    if live is None:
        return [
            f"Live policy {policy['name']!r} is missing. Create it with:\n"
            f"  gh api -X POST -H 'X-GitHub-Api-Version: {API_VERSION}' "
            f"repos/{repo}/actions/policies --input {policy_file}"
        ]
    want, have = normalize(policy), normalize(live)
    problems = []
    for field in COMPARED_FIELDS:
        if want[field] != have[field]:
            problems.append(
                f"{field} differs.\n  file: {json.dumps(want[field], sort_keys=True)}\n"
                f"  live: {json.dumps(have[field], sort_keys=True)}"
            )
    if problems:
        problems.append(
            "Fix with:\n"
            f"  gh api -X PUT -H 'X-GitHub-Api-Version: {API_VERSION}' "
            f"repos/{repo}/actions/policies/{live['id']} --input {policy_file}"
        )
    return problems


def apply(requester: Requester, repo: str, policy: Policy) -> object:
    """Create or update the live policy from the committed file.

    Policies are matched by NAME. Renaming the policy in the JSON therefore does
    not rename the live one: apply would POST a duplicate. To guard against that,
    if the live repo has exactly one other-named policy covering the same
    workflows, apply refuses; rename or delete that policy first.
    """
    body: Policy = {
        "name": policy["name"],
        "enforcement": policy["enforcement"],
        "conditions": policy["conditions"],
        "rules": policy["rules"],
    }
    live = find_live(requester, repo, policy["name"])
    if live is not None:
        return requester("PUT", f"repos/{repo}/actions/policies/{live['id']}", body)
    wanted = set(policy["conditions"]["workflow_path"]["include"])
    lookalikes = [
        full
        for item in list_policies(requester, repo)
        if (full := get_policy(requester, repo, item["id"]))
        and set(full.get("conditions", {}).get("workflow_path", {}).get("include", [])) == wanted
    ]
    if len(lookalikes) == 1:
        other = lookalikes[0]
        raise SystemExit(
            f"Refusing to create {policy['name']!r}: live policy {other.get('name')!r} "
            f"(id {other.get('id')}) already covers the same workflows. Rename it in the "
            f"GitHub UI to match the file (or delete it), then rerun apply."
        )
    return requester("POST", f"repos/{repo}/actions/policies", body)


def _token() -> str:
    token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
    if token:
        return token
    result = subprocess.run(["gh", "auth", "token"], capture_output=True, text=True, check=False)
    if result.returncode != 0 or not result.stdout.strip():
        raise SystemExit("No token: set GH_TOKEN/GITHUB_TOKEN or run `gh auth login`.")
    return result.stdout.strip()


def http_requester(method: str, endpoint: str, body: Policy | None) -> object:
    """Call the GitHub REST API."""
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(
        f"https://api.github.com/{endpoint}",
        data=data,
        method=method,
        headers={
            "Authorization": f"Bearer {_token()}",
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": API_VERSION,
            "Content-Type": "application/json",
        },
    )
    with urllib.request.urlopen(req, timeout=30) as resp:
        return cast(object, json.loads(resp.read()))


def main(argv: list[str] | None = None) -> int:
    """CLI entry point."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("mode", choices=["lint", "drift", "apply"])
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--repo", default=REPO)
    args = parser.parse_args(argv)
    policy = load_policy(args.root / POLICY_FILE)
    if args.mode == "lint":
        problems = lint(args.root)
        ok = f"OK: {len(policy['conditions']['workflow_path']['include'])} policy workflows match."
    elif args.mode == "drift":
        problems = drift(http_requester, args.repo, POLICY_FILE, policy)
        ok = "OK: live Actions policy matches the committed file."
    else:
        print(json.dumps(apply(http_requester, args.repo, policy), indent=2))
        return 0
    for problem in problems:
        print(f"ERROR: {problem}", file=sys.stderr)
    if not problems:
        print(ok)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())

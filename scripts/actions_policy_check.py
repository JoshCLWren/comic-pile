#!/usr/bin/env python3
"""Keep the GitHub Actions policy (pull_request_target allowlist) in version control.

Source of truth: .github/actions-policies/pull-request-target.json

Modes:
  lint   offline; every workflow using pull_request_target must be covered by the
         policy, and the policy must not reference stale or over-broad entries.
  drift  online; the live policy (matched by name) must equal the committed file.
  apply  online; create (POST) or update (PUT) the live policy from the file.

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
from typing import Any

import yaml

ROOT = Path(__file__).resolve().parents[1]
POLICY_FILE = Path(".github/actions-policies/pull-request-target.json")
WORKFLOWS_DIR = Path(".github/workflows")
REPO = "JoshCLWren/comic-pile"
API_VERSION = "2026-03-10"
TARGET_EVENT = "pull_request_target"
COMPARED_FIELDS = ("enforcement", "conditions", "rules")

Json = dict[str, Any]
Requester = Callable[[str, str, Json | None], Json]


def load_policy(path: Path) -> Json:
    """Load the committed policy JSON."""
    return json.loads(path.read_text())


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


def allowed_events(policy: Json) -> set[str]:
    """Union of allowed_events across restrict_action_events rules."""
    events: set[str] = set()
    for rule in policy.get("rules", []):
        if rule.get("type") == "restrict_action_events":
            events.update(rule.get("parameters", {}).get("allowed_events", []))
    return events


def lint(root: Path, policy_file: Path = POLICY_FILE) -> list[str]:
    """Return human-readable problems; empty means the policy covers the workflows."""
    policy = load_policy(root / policy_file)
    paths = policy.get("conditions", {}).get("workflow_path", {})
    excluded = set(paths.get("exclude", []))
    included = [p for p in paths.get("include", []) if p not in excluded]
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
    return problems


def normalize(policy: Json) -> Json:
    """Reduce a policy to the compared fields with order-insensitive sets sorted."""
    out: Json = {k: json.loads(json.dumps(policy.get(k))) for k in COMPARED_FIELDS}
    wf = (out.get("conditions") or {}).get("workflow_path")
    if isinstance(wf, dict):
        for key in ("include", "exclude"):
            wf[key] = sorted(wf.get(key) or [])
    for rule in out.get("rules") or []:
        params = rule.get("parameters") or {}
        if "allowed_events" in params:
            params["allowed_events"] = sorted(params["allowed_events"])
    return out


def find_live(requester: Requester, repo: str, name: str) -> Json | None:
    """Fetch the live policy with this name (list omits rules, so GET by id)."""
    listing = requester("GET", f"repos/{repo}/actions/policies", None)
    for item in listing.get("policies", []):
        if item.get("name") == name:
            return requester("GET", f"repos/{repo}/actions/policies/{item['id']}", None)
    return None


def drift(requester: Requester, repo: str, policy_file: Path, policy: Json) -> list[str]:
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


def apply(requester: Requester, repo: str, policy: Json) -> Json:
    """Create or update the live policy from the committed file."""
    body = {k: policy[k] for k in ("name", "enforcement", "conditions", "rules")}
    live = find_live(requester, repo, policy["name"])
    if live is None:
        return requester("POST", f"repos/{repo}/actions/policies", body)
    return requester("PUT", f"repos/{repo}/actions/policies/{live['id']}", body)


def _token() -> str:
    token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
    if token:
        return token
    result = subprocess.run(["gh", "auth", "token"], capture_output=True, text=True, check=False)
    if result.returncode != 0 or not result.stdout.strip():
        raise SystemExit("No token: set GH_TOKEN/GITHUB_TOKEN or run `gh auth login`.")
    return result.stdout.strip()


def http_requester(method: str, endpoint: str, body: Json | None) -> Json:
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
        return json.loads(resp.read())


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

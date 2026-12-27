"""Comic Pile side of the Rotisserie factory contract (app/adopter checks only)."""

from __future__ import annotations

import re
import tomllib
from collections.abc import Sequence
from pathlib import Path
from types import SimpleNamespace
from typing import Final, cast

import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github" / "workflows"
RUNTIME_STEP = "rotisserie-factory-runtime"
REUSABLE = re.compile(r"^JoshCLWren/rotisserie/\.github/workflows/(?P<name>[a-z0-9-]+\.yml)@main$")

# Callers retired by Rotisserie's installer (a surviving copy would dispatch a missing reusable).
RETIRED_CALLERS: Final = frozenset({"free-model-factory-run.yml", "factory-completion-drain.yml"})


def _installed_workflows() -> list[Path]:
    return sorted(
        path for path in WORKFLOWS.glob("*.yml") if RUNTIME_STEP in path.read_text(encoding="utf-8")
    )


def _callers() -> dict[Path, dict]:
    found = {}
    for path in sorted(WORKFLOWS.glob("*.yml")):
        workflow = yaml.safe_load(path.read_text(encoding="utf-8"))
        jobs = workflow.get("jobs") or {}
        if any(REUSABLE.match(str(job.get("uses", ""))) for job in jobs.values()):
            found[path] = workflow
    return found


def test_deploy_production_dedupes_factory_dispatches_and_serializes_runs() -> None:
    """Factory merges dispatch Deploy Production; manual runs stay distinguishable."""
    text = (WORKFLOWS / "deploy-production.yml").read_text(encoding="utf-8")
    workflow = yaml.safe_load(text)
    triggers = workflow[True] if True in workflow else workflow["on"]
    source = triggers["workflow_dispatch"]["inputs"]["source"]
    assert source["default"] == "manual"
    assert source["type"] == "choice"
    assert {"manual", "factory-merge"} <= set(source["options"])
    run_name = workflow["run-name"]
    assert "inputs.source" in run_name and "inputs.reason" in run_name
    assert "Deploy Production [source={0}]" in run_name
    assert workflow["concurrency"] == {"group": "vercel-production", "cancel-in-progress": False}
    assert "DISPATCH_SOURCE: ${{ github.event.inputs.source || 'manual' }}" in text
    assert (
        '"$GITHUB_EVENT_NAME" == "workflow_dispatch" && "$DISPATCH_SOURCE" != "factory-merge"'
        in text
    )
    preflight = workflow["jobs"]["preflight"]
    assert preflight["steps"][0]["with"]["ref"] == "main"


def test_revision_is_published_before_preflight_dependencies() -> None:
    """A selected checkout remains attributable even when setup/preflight fails."""
    deploy = (WORKFLOWS / "deploy-production.yml").read_text(encoding="utf-8")
    preflight = deploy.split("  preflight:")[1].split("  deploy:")[0]
    assert preflight.index("Publish selected deployment revision") < preflight.index(
        "Require Vercel token"
    )
    assert "deployment-attempt-${{ github.run_attempt }}" in preflight
    assert "run_attempt: $run_attempt" in preflight
    assert "steps.revision.outputs.deploy_sha" in preflight


def test_recovery_workflow_uses_trusted_main_and_heartbeat() -> None:
    """Repair reconciliation runs on failures and latched freezes without secrets."""
    workflow = (WORKFLOWS / "production-deploy-recovery.yml").read_text(encoding="utf-8")
    assert "workflows: [Deploy Production]" in workflow
    assert "cron:" in workflow
    assert "ref: main" in workflow
    assert "secrets." not in workflow
    deploy = (WORKFLOWS / "deploy-production.yml").read_text(encoding="utf-8")
    assert 'COMICPILE_BUILD_SHA="$(git rev-parse HEAD)"' in deploy
    assert "--prebuilt" in deploy
    assert "--meta comicpileBuildMode=prebuilt" in deploy
    assert ".build.revision == $sha" in deploy


def test_main_health_reporting_does_not_create_tickets() -> None:
    """Main health stays an observable CI signal, never a backlog producer."""
    gate = (WORKFLOWS / "main-health-gate.yml").read_text(encoding="utf-8")
    workflow = yaml.safe_load(gate)
    for fragment in ("workflow_run:", "types: [completed]", "github.event.workflow_run.conclusion", "if: ${{ github.event_name == 'workflow_run'", "if: ${{ github.event_name == 'schedule' }}", "github.event.workflow_run.head_sha || 'scheduled'", "factory:ready", "Sustained red main with ready fix waiting", "gh api"):
        assert fragment in gate, fragment
    for forbidden in ("issues: write", "gh issue create", "gh issue close", "Open or refresh main-breakage", "Auto-close main-breakage"):
        assert forbidden not in gate, forbidden
    triggers = workflow[True] if True in workflow else workflow["on"]
    assert triggers["schedule"] == [{"cron": "*/15 * * * *"}]
    assert workflow["permissions"] == {"contents": "read", "actions": "read", "pull-requests": "read"}


def test_pr_and_main_ci_cancel_superseded_heads_per_ref() -> None:
    """PR CI is per-PR (cancel stale same-PR run); main runs are per-event, per-ref (no cancel).

    Replaces the broken five-bucket run_number scheme that cross-replaced pending
    PR runs and left PRs without a terminal required CI Summary.
    """
    c = yaml.safe_load((WORKFLOWS / "ci.yml").read_text(encoding="utf-8"))["concurrency"]
    group = str(c["group"])
    assert c["cancel-in-progress"] == "${{ github.event_name == 'pull_request' }}"
    assert "github.event_name == 'pull_request'" in group
    assert "github.event.pull_request.number" in group
    assert "github.ref" in group
    assert "format('{0}-pr-{1}', github.workflow, github.event.pull_request.number)" in group
    # A long scheduled full run must not hold up the quick run of a newer push.
    assert "github.workflow, github.event_name, github.ref)" in group
    assert "pr-bucket-" not in group
    assert "run_number" not in group


def test_ci_summary_keeps_workflow_and_shell_gates_without_factory_tests() -> None:
    """Factory tests run in Rotisserie; Comic Pile CI still lints every workflow and script."""
    ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
    actions = "\n".join(
        path.read_text(encoding="utf-8")
        for path in sorted((ROOT / ".github" / "actions").glob("*/action.yml"))
    )
    summary = yaml.safe_load(ci)["jobs"]["check-all-jobs"]
    assert {"script-guards", "workflow-guards"} <= set(summary["needs"])
    assert "factory-complete-tests" not in ci + actions
    assert "tests/test_factory_" not in ci + actions
    assert "test_factory_ci_scope.py" in ci + actions
    assert "factory-fast-merge-wakeup:" not in ci + actions
    assert "actions: write" not in ci + actions


def test_installed_factory_workflows_track_rotisserie_main() -> None:
    """Every installed workflow runs the latest Rotisserie main, without secrets."""
    installed = _installed_workflows()
    assert installed
    refs = set()
    for path in installed:
        workflow = yaml.safe_load(path.read_text(encoding="utf-8"))
        for job in (workflow.get("jobs") or {}).values():
            for step in job.get("steps") or []:
                options = step.get("with") or {}
                if options.get("repository") == "JoshCLWren/rotisserie" and "runtime" in str(
                    options.get("path", "")
                ):
                    refs.add(options["ref"])
                    assert options["persist-credentials"] is False, path.name
                    assert "ssh-key" not in options, path.name
    assert refs == {"main"}


def test_factory_workflows_are_thin_callers_of_rotisserie_main() -> None:
    """Factory logic lives in Rotisserie; each caller here names its secrets explicitly."""
    callers = _callers()
    assert len(callers) > 30
    for path, workflow in callers.items():
        assert list(workflow["jobs"]) == ["rotisserie"], path.name
        job = workflow["jobs"]["rotisserie"]
        allowed = {"cache-mode", "uses", "with", "secrets"}
        if path.name == "factory-ready-merge-drain.yml" and "if" in job:
            # Only the CI-completion wake may skip the drain on a failed
            # event. No other caller may add a job-level condition.
            assert job["if"] == (
                "${{ github.event_name != 'workflow_run' || "
                "github.event.workflow_run.conclusion == 'success' }}"
            ), path.name
            allowed.add("if")
        assert set(job) <= allowed, path.name
        called = REUSABLE.match(job["uses"])
        assert called is not None and called["name"] == path.name, path.name
        assert job.get("secrets") != "inherit", path.name
        assert "permissions" in workflow, path.name


def test_retired_factory_callers_stay_deleted() -> None:
    """Retired callers point at reusable workflows Rotisserie deleted.

    ``factory/install/install.py`` keeps a ``RETIRED`` set and unlinks those
    callers, so a surviving copy means this repository still ships a dispatch
    entry whose ``uses:`` target no longer exists.
    """
    assert [
        name for name in RETIRED_CALLERS if (WORKFLOWS / name).exists()
    ] == []


def _migration_gate_reasons(proposed: list[str], base_names: list[str]) -> list[str]:
    """Mirror the factory migration gate's decisions for added files.

    The gate itself (`factory_migration_families.changes` +
    `factory_migration_versions.conflicts`) lives in Rotisserie. This mirrors
    its decision-relevant branches against this repo's declared family: a
    proposal whose name does not match the family pattern is ambiguous and
    denied, a version already on the base or repeated within the PR is
    denied, and `increasing` (when set) also denies a version at or below
    the base top. It pins the adopter config so the pattern cannot silently
    admit a shape the gate would pass but refinery would refuse at deploy.
    """
    config = tomllib.loads((ROOT / ".rotisserie" / "config.toml").read_text(encoding="utf-8"))
    (family,) = config["migrations"]
    pattern = re.compile(family["version"])
    directory = family["directory"]
    existing: dict[int, str] = {}
    for name in base_names:
        match = pattern.fullmatch(name)
        if match and match.group("version").isdigit():
            existing.setdefault(int(match.group("version")), directory + name)
    reasons: list[str] = []
    seen: dict[int, str] = {}
    for name in proposed:
        path = directory + name
        match = pattern.fullmatch(name)
        digits = match.group("version") if match else ""
        version = int(digits) if digits.isdigit() else None
        if version is None:
            reasons.append(
                f"{path} (added) is not a new {family['family']} migration whose name "
                f"matches {pattern.pattern}; add a new file instead"
            )
            continue
        if version in seen:
            reasons.append(f"{path} and {seen[version]} both use version {version}")
            continue
        seen[version] = path
        top = max(existing, default=0)
        if version in existing and existing[version] != path:
            reasons.append(
                f"{path} uses version {version}, which the base branch already has "
                f"as {existing[version]}"
            )
        elif family.get("increasing", False) and version <= top and version not in existing:
            reasons.append(f"{path} uses version {version}, but the base branch is already at {top}")
    return reasons


def test_migration_family_rejects_new_versioned_files_and_admits_unversioned() -> None:
    """New `V<n>` files are denied (refinery would refuse them); `U<epoch>` pass."""
    base = sorted(path.name for path in (ROOT / "native/migrate/migrations").glob("*.sql"))
    assert base, "legacy V migration history must be present"
    # Untouched legacy history is not a proposal: the gate only checks changes.
    assert _migration_gate_reasons([], base) == []
    versioned = _migration_gate_reasons(["V100__new.sql"], base)
    assert versioned and "add a new file instead" in versioned[0]
    assert _migration_gate_reasons(["U1790000000__new.sql"], base) == []
    # A branch minted earlier still lands after main moved past its number.
    future_base = [*base, "U1790001000__later.sql"]
    assert _migration_gate_reasons(["U1789999999__earlier.sql"], future_base) == []
    # Duplicate numbers stay denied, against the base and within one PR.
    assert _migration_gate_reasons(["U1790001000__clash.sql"], future_base)
    assert _migration_gate_reasons(["U1790000000__a.sql", "U1790000000__b.sql"], base)


def test_adopter_config_names_this_repository() -> None:
    """The adopter config keeps this repository.

    Marker prefixes are derived from the repository name by the factory
    runtime (factory_adopter.marker_prefix), so no marker namespace is
    configured here.
    """
    config = tomllib.loads((ROOT / ".rotisserie" / "config.toml").read_text(encoding="utf-8"))
    assert config["repository"] == {
        "host": "github.com",
        "owner": "JoshCLWren",
        "name": "comic-pile",
    }


def test_merge_drain_caller_drops_retired_coderabbit_jev_input() -> None:
    """The drain no longer requests CodeRabbit, so its caller passes no unused Jev key."""
    drain = yaml.safe_load(
        (WORKFLOWS / "factory-ready-merge-drain.yml").read_text(encoding="utf-8")
    )
    drain_secrets = drain["jobs"]["rotisserie"].get("secrets") or {}
    assert "OPENROUTER_JEV_API_KEY" not in drain_secrets
    # Jev still ranks ordinary factory work; that dispatcher wiring stays intact.
    dispatch = (WORKFLOWS / "fixed-model-factory-dispatch.yml").read_text(encoding="utf-8")
    assert "OPENROUTER_JEV_API_KEY" in dispatch


_EXPRESSION = re.compile(r"\$\{\{(?P<body>.*?)\}\}")
_EXPRESSION_TOKEN = re.compile(
    r"\s*(?:'(?P<string>[^']*)'|(?P<number>\d+)|(?P<name>[A-Za-z_][A-Za-z0-9_]*)|"
    r"(?P<operator>&&|\|\||==|!|\(|\)|\[|\]|\.))"
)


def _workflow_run_context(
    *,
    name: str = "CI Summary",
    conclusion: str = "success",
    pr_number: int | None = 42,
    head_sha: str = "head-sha",
) -> dict[str, object]:
    """The ``github.event.workflow_run`` fields the concurrency expressions read."""
    run = SimpleNamespace(
        name=name,
        conclusion=conclusion,
        head_sha=head_sha,
        pull_requests=[SimpleNamespace(number=pr_number)],
    )
    return {"github": SimpleNamespace(event=SimpleNamespace(workflow_run=run))}


def _tokenize(expression: str) -> list[tuple[str, object]]:
    tokens: list[tuple[str, object]] = []
    expression = expression.strip()
    position = 0
    while position < len(expression):
        match = _EXPRESSION_TOKEN.match(expression, position)
        assert match is not None, f"unsupported expression syntax at {expression[position:]!r}"
        position = match.end()
        kind = match.lastgroup
        assert kind is not None
        text = match.group(kind)
        tokens.append((kind, int(text) if kind == "number" else text))
    return tokens


class _GithubExpression:
    """Evaluate the small GitHub expression subset used by concurrency keys.

    ``&&``/``||`` return operands (as on GitHub), which the group suffix relies
    on: ``<predicate> && 'review-failure' || 'state'``.
    """

    def __init__(self, expression: str, context: dict[str, object]) -> None:
        self.tokens = _tokenize(expression)
        self.context = context
        self.position = 0

    def evaluate(self) -> object:
        value = self._or()
        assert self.position == len(self.tokens), f"trailing tokens: {self.tokens[self.position:]}"
        return value

    def _peek(self) -> tuple[str, object] | None:
        if self.position < len(self.tokens):
            return self.tokens[self.position]
        return None

    def _take(self, expected: str | None = None) -> tuple[str, object]:
        token = self._peek()
        assert token is not None, "unexpected end of expression"
        if expected is not None:
            assert token == ("operator", expected), f"expected {expected!r}, got {token!r}"
        self.position += 1
        return token

    def _or(self) -> object:
        value = self._and()
        while self._peek() == ("operator", "||"):
            self._take("||")
            right = self._and()
            value = value or right
        return value

    def _and(self) -> object:
        value = self._not()
        while self._peek() == ("operator", "&&"):
            self._take("&&")
            right = self._not()
            value = right if value else value
        return value

    def _not(self) -> object:
        if self._peek() == ("operator", "!"):
            self._take("!")
            return not self._not()
        left = self._primary()
        if self._peek() == ("operator", "=="):
            self._take("==")
            return left == self._primary()
        return left

    def _primary(self) -> object:
        kind, value = self._take()
        if kind in {"string", "number"}:
            return value
        if (kind, value) == ("operator", "("):
            result = self._or()
            self._take(")")
            return result
        assert kind == "name", f"unexpected token {(kind, value)!r}"
        resolved: object = self.context[str(value)]
        while True:
            token = self._peek()
            if token == ("operator", "."):
                self._take(".")
                _, attribute = self._take()
                resolved = getattr(resolved, str(attribute), None)
            elif token == ("operator", "["):
                self._take("[")
                _, index = self._take()
                self._take("]")
                assert isinstance(resolved, Sequence)
                resolved = resolved[int(cast(int, index))]
            else:
                return resolved


def _render_concurrency(template: object, context: dict[str, object]) -> object:
    """Render a concurrency value for one event context, as GitHub would."""
    assert isinstance(template, str), template
    matches = list(_EXPRESSION.finditer(template))
    assert matches, f"no expression in {template!r}"
    if len(matches) == 1 and matches[0].group(0) == template:
        return _GithubExpression(matches[0].group("body"), context).evaluate()
    rendered = ""
    last = 0
    for match in matches:
        rendered += template[last : match.start()]
        rendered += str(_GithubExpression(match.group("body"), context).evaluate())
        last = match.end()
    return rendered + template[last:]


def test_check_completion_wakeup_coalesces_superseded_runs() -> None:
    """A check burst for one PR keeps one live and one pending projection run.

    The projection reads current check/lease state, so an older completion for
    the same PR is superseded by a newer one. Review-failure completions stay in
    their own group and are not cancelled: they persist a cooldown for the current commit
    before waking. Other workflow_run consumers must not cancel side effects.

    The concurrency expressions are evaluated for concrete events, so flipping
    either the cancelling boolean or a group suffix fails here.
    """
    concurrency = yaml.safe_load((WORKFLOWS / "factory-check-projection.yml").read_text(encoding="utf-8"))["concurrency"]
    assert concurrency["queue"] == "single"

    # (workflow_run name, conclusion, PR, expected group, expected cancel).
    # The durable cooldown for the current commit is written only for a failed review run:
    # those runs are never cancelled and never share a group with state runs.
    cases = (
        ("PR-Agent Advisory Review", "failure", 42, "factory-check-projection-42-review-failure", False),
        ("Local Ollama Review", "failure", 7, "factory-check-projection-7-review-failure", False),
        ("PR-Agent Advisory Review", "success", 42, "factory-check-projection-42-state", True),
        ("CI Summary", "failure", 42, "factory-check-projection-42-state", True),
        # Different PRs never share a group.
        ("CI Summary", "success", 43, "factory-check-projection-43-state", True),
        # A run with no PR stays in its own bucket.
        ("CI Summary", "success", None, "factory-check-projection-no-pr-state", True),
    )
    for name, conclusion, pr_number, group, cancel in cases:
        context = _workflow_run_context(name=name, conclusion=conclusion, pr_number=pr_number)
        assert _render_concurrency(concurrency["group"], context) == group, (name, conclusion)
        assert _render_concurrency(concurrency["cancel-in-progress"], context) is cancel, (name, conclusion)

    health = yaml.safe_load((WORKFLOWS / "main-health-gate.yml").read_text(encoding="utf-8"))
    assert health["concurrency"]["cancel-in-progress"] is True
    for head_sha in ("aaa", "bbb"):
        assert _render_concurrency(health["concurrency"]["group"], _workflow_run_context(head_sha=head_sha)) == f"main-health-gate-{head_sha}"

    dependabot_concurrency = yaml.safe_load((WORKFLOWS / "dependabot-auto-merge.yml").read_text(encoding="utf-8"))["concurrency"]
    assert dependabot_concurrency["queue"] == "single"
    # It can merge and dispatch a deploy, so an in-flight run is never cancelled.
    assert dependabot_concurrency["cancel-in-progress"] is False
    for pr_number in (42, 43):
        assert _render_concurrency(dependabot_concurrency["group"], _workflow_run_context(pr_number=pr_number)) == f"dependabot-auto-merge-{pr_number}"
    fallback = _workflow_run_context(pr_number=None, head_sha="abc123")
    assert _render_concurrency(dependabot_concurrency["group"], fallback) == "dependabot-auto-merge-abc123"


def test_dispatch_callers_pass_the_meta_lane_secret() -> None:
    """The Meta Muse Ember lane only exists here once a caller passes its key.

    The reusable dispatcher derives the lane from ``secrets.META_API_KEY``
    (``FACTORY_HAS_META_API_KEY``) and defers every meta worker when it is
    empty, so a stale caller silently disables the whole provider.
    """
    for name in ("fixed-model-factory-dispatch.yml", "free-model-factory-entry.yml"):
        workflow = yaml.safe_load((WORKFLOWS / name).read_text(encoding="utf-8"))
        secrets = workflow["jobs"]["rotisserie"].get("secrets") or {}
        assert secrets.get("META_API_KEY") == "${{ secrets.META_API_KEY }}", name


def test_no_tracked_workflow_requests_coderabbit_reviews() -> None:
    """Tracked ComicPile workflows only: no local request, schedule or wait marker.

    The live reusable drain lives in Rotisserie (#415/#416). Its removal is
    verified by the recorded merge-drain run, not by this repository guard.
    """
    request_markers = ("@coderabbitai", "coderabbitai review", "hourly_coderabbit_review.py")
    for path in sorted(WORKFLOWS.glob("*.yml")):
        text = path.read_text(encoding="utf-8").lower()
        for marker in request_markers:
            assert marker not in text, (
                f"tracked workflow {path.name} requests CodeRabbit via {marker}"
            )


def test_agent_instructions_drop_stale_coderabbit_waiting() -> None:
    """Stale monitoring instructions are gone; the narrow legacy advisory note remains."""
    orchestrator = (ROOT / ".claude" / "skills" / "orchestrator" / "SKILL.md").read_text(encoding="utf-8")
    visibility = (ROOT / "docs" / "FACTORY_GITHUB_VISIBILITY.md").read_text(encoding="utf-8")
    for text in (orchestrator, visibility):
        lowered = text.lower()
        assert "waiting for coderabbit" not in lowered
        assert "asks jev to request coderabbit" not in lowered
    assert "Historical CodeRabbit review bodies and inline comments stay advisory" in visibility


def test_main_health_gate_scheduled_concurrency_uses_fallback() -> None:
    """Schedule runs have no workflow_run payload and use the scheduled group."""
    health = yaml.safe_load((WORKFLOWS / "main-health-gate.yml").read_text(encoding="utf-8"))
    context = {"github": SimpleNamespace(event=SimpleNamespace())}
    assert _render_concurrency(health["concurrency"]["group"], context) == "main-health-gate-scheduled"

"""Comic Pile's side of the Rotisserie factory contract.

The factory code and its tests live in JoshCLWren/rotisserie. These checks cover
what stays in this repository: app workflows the factory relies on, the
installed factory workflows, and the adopter configuration.
"""

from __future__ import annotations

import posixpath
import re
import subprocess
import tomllib
import unicodedata
from pathlib import Path
from typing import Final

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github" / "workflows"
RUNTIME_STEP = "rotisserie-factory-runtime"
REUSABLE = re.compile(r"^JoshCLWren/rotisserie/\.github/workflows/(?P<name>[a-z0-9-]+\.yml)@main$")

# Callers Rotisserie's installer has retired (factory/install/install.py RETIRED).
# The installer deletes them from adopters, and a caller whose reusable workflow is
# gone fails on dispatch, so a surviving copy is stale scaffolding.
RETIRED_CALLERS: Final = frozenset({"free-model-factory-run.yml", "factory-completion-drain.yml"})

# Directories Rotisserie's overlay owns outright (factory/install/overlay-paths.txt).
# Adopters commit exactly these files there; everything else is factory code that
# belongs to Rotisserie's main branch and arrives through the run-time overlay.
ADOPTER_OWNED_IN_FACTORY_DIRS: Final = (
    ".github/scripts/dispatch-production-deploy.sh",
    ".github/scripts/verify_vercel_production.py",
    ".github/actions/fork-ci-toolchain/",
)

# Paths the overlay installs outside those directories. They live in directories the
# adopter mostly owns (scripts/, docs/) or beside adopter state, so they are named
# rather than swallowed by a directory rule. A tracked copy is re-vendoring.
OVERLAY_OWNED_PATHS: Final = frozenset(
    {
        # Factory adopter state schema.
        ".github/factory-state.sqlite.sql",
        # Agent instructions the factory runs from the adopter checkout.
        ".opencode/agents/pr-reviewer.md",
        ".opencode/agents/release-writer.md",
        # Entry points the factory and operator console run from the adopter checkout.
        "scripts/factory-status.py",
        "scripts/factory_eligibility.py",
        "scripts/local-factory-acp-review.mjs",
        "scripts/next_task.py",
        "scripts/opencode-factory-heartbeat.sh",
        "scripts/opencode-factory-overnight.sh",
        "scripts/opencode-factory.sh",
        "scripts/opencode-model-catalog.sh",
        "scripts/opencode-model-manifest.sh",
        "scripts/opencode-model-scout.sh",
        "scripts/opencode-permission-setup.sh",
        "scripts/release_neon_publish.py",
        "scripts/release_reconcile.py",
        "scripts/release_writer.py",
        "scripts/select_fcm_nvidia_model.py",
        "scripts/sync_public_factory_snapshot.py",
        # Factory reference documentation the overlay keeps beside the runtime.
        "docs/FACTORY_API_BUDGET_PUBLISHING.md",
        "docs/FACTORY_CANONICAL_MODEL_IDS.md",
        "docs/FACTORY_CHECKPOINTS.md",
        "docs/FACTORY_QUEUE_ELIGIBILITY.md",
        "docs/FACTORY_RESOURCE_MEASUREMENTS.md",
        "docs/FACTORY_STATE_STORE.md",
        "docs/LOCAL_FACTORY_REVIEW.md",
        "docs/ROTISSERIE_ADOPTER.md",
        "docs/WORKER_APP_PROVISIONING.md",
    }
)
# Overlay directories installed beside adopter-owned ones; matched by prefix.
OVERLAY_OWNED_TREES: Final = (
    ".agents/skills/crouton-factory-codex/",
    ".agents/skills/local-factory-next-task/",
    ".agents/skills/local-factory-session/",
    ".agents/skills/model-recommendation/",
)
FACTORY_DIRS: Final = (".github/scripts/", ".github/actions/")
# Directories the adopter mostly owns, where a factory-named file is still factory code.
FACTORY_MIXED_DIRS: Final = ("scripts/", "tests/", ".agents/skills/")
FACTORY_NAME: Final = re.compile(r"(^|/)(test_)?factory[_-]")
FACTORY_SKILL_PREFIXES: Final = (
    ".agents/skills/local-factory-",
    ".agents/skills/crouton-factory-",
)
# Adopter tooling that legitimately carries a factory name.
ADOPTER_OWNED_FACTORY_NAMES: Final = frozenset(
    {
        "scripts/factory-run",  # thin wrapper over the Rotisserie console
        "scripts/factory_ci_scope.py",  # trusted-base CI fast-path classifier
        "scripts/test_factory_ci_scope.py",
    }
)
OVERLAY_MANIFEST: Final = (
    ROOT / ".rotisserie" / "runtime" / "factory" / "install" / "overlay-paths.txt"
)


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
    assert "workflow_run:" in gate
    assert "types: [completed]" in gate
    assert "github.event.workflow_run.conclusion" in gate
    assert "issues: write" not in gate
    assert "gh issue create" not in gate
    assert "gh issue close" not in gate
    assert "Open or refresh main-breakage" not in gate
    assert "Auto-close main-breakage" not in gate


def test_pr_ci_cancels_superseded_heads_without_canceling_main() -> None:
    """PR CI cancels stale heads while main-branch CI stays non-canceling."""
    ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
    assert (
        "group: ci-${{ github.workflow }}-${{ github.event.pull_request.number || github.ref }}"
        in ci
    )
    assert "cancel-in-progress: ${{ github.event_name == 'pull_request' }}" in ci


def test_ci_summary_keeps_workflow_and_shell_gates_without_factory_tests() -> None:
    """Factory tests run in Rotisserie; Comic Pile CI still lints every workflow and script."""
    ci = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
    summary = yaml.safe_load(ci)["jobs"]["check-all-jobs"]
    assert {"script-checks", "factory-actionlint", "factory-shellcheck"} <= set(summary["needs"])
    assert "factory-complete-tests" not in ci
    assert "tests/test_factory_" not in ci
    assert "test_factory_ci_scope.py" in ci
    assert "factory-fast-merge-wakeup:" not in ci
    assert "actions: write" not in ci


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
        assert set(job) <= {"cache-mode", "uses", "with", "secrets"}, path.name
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


def _tracked(paths: list[str] | None = None) -> list[str]:
    command = ["git", "ls-files"]
    if paths:
        command.extend(paths)
    return subprocess.run(
        command, cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout.splitlines()


def _folded(path: str) -> str:
    """Comparison form: dot segments resolved, NFC, case-folded.

    This is what a case-insensitive, normalization-insensitive volume (APFS by
    default) resolves, applied on every host so the verdict never depends on the
    local filesystem. Windows-only equivalences (backslash separators, trailing
    dots or spaces) and percent escapes are not folded: the factory runs on
    Linux and macOS, and nothing here decodes escapes.
    """
    folded = unicodedata.normalize("NFC", posixpath.normpath(path)).casefold()
    return folded + "/" if path.endswith("/") else folded


def _under(path: str, prefixes: tuple[str, ...]) -> bool:
    return any(path.startswith(_folded(prefix)) for prefix in prefixes)


def _overlay_owns(path: str) -> bool:
    return path in {_folded(entry) for entry in OVERLAY_OWNED_PATHS} or _under(
        path, OVERLAY_OWNED_TREES
    )


def _adopter_owned_in_factory_dir(path: str) -> bool:
    """Whether ``path`` is an allowlisted adopter file or inside an allowlisted dir."""
    for allowed in ADOPTER_OWNED_IN_FACTORY_DIRS:
        allowed = _folded(allowed)
        if allowed.endswith("/"):
            if path.startswith(allowed):
                return True
        elif path == allowed:
            return True
    return False


def _revendored(tracked: list[str]) -> list[str]:
    """Return tracked paths that duplicate code the overlay installs."""
    violations = []
    for original in tracked:
        path = _folded(original)
        if _overlay_owns(path):
            violations.append(original)
        elif _under(path, FACTORY_DIRS) and not _adopter_owned_in_factory_dir(path):
            # The overlay owns these directories outright; only adopter files belong.
            violations.append(original)
        elif _under(path, FACTORY_MIXED_DIRS) and (
            _under(path, FACTORY_SKILL_PREFIXES)
            or (
                FACTORY_NAME.search(path)
                and path not in {_folded(name) for name in ADOPTER_OWNED_FACTORY_NAMES}
            )
        ):
            violations.append(original)
    return violations


def test_factory_code_is_not_tracked_here() -> None:
    """Factory code belongs to Rotisserie; a tracked copy blocks the overlay.

    ``overlay.sh`` refuses to copy over a tracked path, so a committed factory
    script either aborts the factory run or serves as the executing copy.
    """
    assert _revendored(_tracked()) == []


def test_factory_dir_allowlist_matches_whole_paths_not_prefixes() -> None:
    """Only the exact adopter files and directory contents are exempt, in any case."""
    allowed_files = [path for path in ADOPTER_OWNED_IN_FACTORY_DIRS if not path.endswith("/")]
    assert allowed_files
    for allowed in allowed_files:
        stem, dot, extension = allowed.rpartition(".")
        assert dot, allowed
        for sibling in (allowed + ".factory", f"{stem}X{dot}{extension}"):
            assert _revendored([sibling]) == [sibling], sibling
            assert _revendored([sibling.upper()]) == [sibling.upper()], sibling
        assert _revendored([allowed]) == [], allowed
        assert _revendored([allowed.upper()]) == [], allowed
    for allowed in [path for path in ADOPTER_OWNED_IN_FACTORY_DIRS if path.endswith("/")]:
        assert _revendored([allowed + "action.yml"]) == [], allowed
        # A sibling directory that merely shares the name is not inside it, in any case.
        rogue = allowed.rstrip("/") + "-rogue/action.yml"
        assert _revendored([rogue, rogue.upper()]) == [rogue, rogue.upper()]


@pytest.mark.parametrize(
    "path",
    [
        ".github/scripts/factory-rogue.sh",
        ".github/actions/rogue-action/action.yml",
        "scripts/factory-rogue.py",
        "scripts/factory-status.py",
        "docs/FACTORY_STATE_STORE.md",
        ".agents/skills/local-factory-loop/SKILL.md",
        ".GITHUB/SCRIPTS/factory-rogue.sh",
        ".github/actions/fork-ci-toolchain/../factory-rogue/action.yml",
    ],
)
def test_known_factory_paths_are_rejected(path: str) -> None:
    """Real factory code, a case variant, or a path escaping an allowed dir still fails."""
    assert _revendored([path]) == [path]


def test_factory_boundary_matches_the_overlay_manifest_when_available() -> None:
    """This module's named paths track Rotisserie's real overlay manifest.

    The manifest only exists in a workspace where the factory runtime is overlaid,
    so this is a drift check for local and factory runs; CI asserts the boundary
    above from the same names.
    """
    if not OVERLAY_MANIFEST.is_file():
        pytest.skip("no Rotisserie overlay checkout in this workspace")
    claimed = {
        line for line in OVERLAY_MANIFEST.read_text(encoding="utf-8").splitlines() if line.strip()
    }
    claimed = {line for line in claimed if not line.startswith("#")}
    # Inside the overlay-owned directories the prefix rule is already complete.
    claimed = {line for line in claimed if not line.startswith(FACTORY_DIRS)}
    assert {path for path in claimed if not path.endswith("/")} <= OVERLAY_OWNED_PATHS
    assert {path for path in claimed if path.endswith("/")} <= set(OVERLAY_OWNED_TREES)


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
    orchestrator = (ROOT / ".claude" / "skills" / "orchestrator" / "SKILL.md").read_text(
        encoding="utf-8"
    )
    visibility = (ROOT / "docs" / "FACTORY_GITHUB_VISIBILITY.md").read_text(encoding="utf-8")
    for text in (orchestrator, visibility):
        lowered = text.lower()
        assert "waiting for coderabbit" not in lowered
        assert "asks jev to request coderabbit" not in lowered
    assert "Historical CodeRabbit review bodies and inline comments stay advisory" in visibility

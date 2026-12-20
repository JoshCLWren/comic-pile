"""Comic Pile's side of the Rotisserie factory code boundary.

Factory code lives in JoshCLWren/rotisserie and arrives through the run-time
overlay. These checks keep a copy of it from being re-vendored here, which would
block the overlay or become the executing copy. Split from
``test_rotisserie_adopter_contract.py`` to keep each module under the size limit.
"""

from __future__ import annotations

import os
import posixpath
import re
import subprocess
import unicodedata
from pathlib import Path
from collections.abc import Iterable
from typing import Final

import pytest

ROOT = Path(__file__).resolve().parents[1]

# Directories Rotisserie's overlay owns outright (factory/install/overlay-paths.txt).
# Adopters commit exactly these files there; everything else is factory code that
# belongs to Rotisserie's main branch and arrives through the run-time overlay.
ADOPTER_OWNED_IN_FACTORY_DIRS: Final = (
    ".github/scripts/dispatch-production-deploy.sh",
    ".github/scripts/install-vercel-cli.sh",
    ".github/scripts/verify_vercel_production.py",
    ".github/actions/anti-slop/",
    ".github/actions/ci-summary/",
    ".github/actions/docs-code-paths/",
    ".github/actions/factory-fast-contracts/",
    ".github/actions/factory-scope/",
    ".github/actions/fork-ci-toolchain/",
    ".github/actions/fork-image-build/",
    ".github/actions/frontend-typecheck/",
    ".github/actions/frontend-unit-shards/",
    ".github/actions/frontend-unit-tests/",
    ".github/actions/image-build/",
    ".github/actions/production-migrations/",
    ".github/actions/python-lint/",
    ".github/actions/python-tests/",
    ".github/actions/python-typecheck/",
    ".github/actions/rust-ingress/",
    ".github/actions/script-guards/",
    ".github/actions/test-determinism-guard/",
    ".github/actions/ui-audit/",
    ".github/actions/workflow-guards/",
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
    "scripts/opencode-factory-heartbeat/",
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


def _overlay_manifest_path() -> Path:
    return Path(os.environ.get("ROTISSERIE_MANIFEST_PATH", str(OVERLAY_MANIFEST)))


def _load_overlay_manifest() -> set[str]:
    """Return manifest entries, or fail/skip loudly when unavailable.

    CI checks out JoshCLWren/rotisserie so this drift guard runs on every PR.
    A missing manifest in CI is a job bug, not a pass. Local workspaces without
    the overlay skip with an explicit reason.
    """
    manifest = _overlay_manifest_path()
    if not manifest.is_file():
        if os.environ.get("CI"):
            pytest.fail(
                "Rotisserie overlay manifest is missing in CI; the workflow-guards "
                "job must check out JoshCLWren/rotisserie so this drift guard runs "
                f"(looked for {manifest})"
            )
        pytest.skip(
            "no Rotisserie overlay manifest in this workspace; CI provides it via the "
            "workflow-guards Rotisserie checkout"
        )
    return {
        line
        for line in manifest.read_text(encoding="utf-8").splitlines()
        if line.strip() and not line.startswith("#")
    }


def test_factory_boundary_matches_the_overlay_manifest_when_available() -> None:
    """This module's named paths track Rotisserie's real overlay manifest."""
    claimed = _load_overlay_manifest()
    # Inside the overlay-owned directories the prefix rule is already complete.
    claimed = {line for line in claimed if not line.startswith(FACTORY_DIRS)}
    assert {path for path in claimed if not path.endswith("/")} <= OVERLAY_OWNED_PATHS
    assert {path for path in claimed if path.endswith("/")} <= set(OVERLAY_OWNED_TREES)


def _normalized(path: str) -> str:
    """Resolve dot segments and keep a trailing slash. Case stays significant.

    The workflows run on Linux, where a ref with another case does not resolve,
    so coverage is never case-insensitive.
    """
    normalized = unicodedata.normalize("NFC", posixpath.normpath(path))
    return normalized + "/" if path.endswith("/") else normalized


def _manifest_covers(path: str, manifest: Iterable[str]) -> bool:
    """Whether an overlay manifest entry provides ``path``.

    A file entry covers only that exact path. A directory entry (trailing slash)
    covers every path inside it. A sibling that only shares a name prefix is not
    inside it, and dot segments cannot escape it.
    """
    target = _normalized(path)
    for entry in manifest:
        normalized_entry = _normalized(entry)
        if normalized_entry.endswith("/"):
            if target.startswith(normalized_entry):
                return True
        elif target == normalized_entry:
            return True
    return False


SYNTHETIC_MANIFEST: Final = frozenset(
    {
        ".github/scripts/",
        "scripts/opencode-factory-heartbeat/",
        ".github/actions/factory-store/action.yml",
    }
)


@pytest.mark.parametrize(
    "path",
    [
        ".github/scripts/factory_opencode_go.py",
        ".github/scripts/nested/tool.sh",
        "scripts/opencode-factory-heartbeat/run.sh",
        ".github/actions/factory-store/action.yml",
    ],
)
def test_manifest_entries_cover_exact_files_and_directory_contents(path: str) -> None:
    """A file entry covers itself, and a directory entry covers paths inside it."""
    assert _manifest_covers(path, SYNTHETIC_MANIFEST)


@pytest.mark.parametrize(
    "path",
    [
        ".github/scriptsx/tool.py",
        ".github/script/tool.py",
        ".github/scripts",
        "scripts/opencode-factory-heartbeat-old/run.sh",
        ".github/scripts/../workflows/ci.yml",
        ".github/actions/factory-store/action.yml.bak",
        ".github/actions/factory-store/other.yml",
        ".GITHUB/scripts/tool.py",
    ],
)
def test_manifest_entries_reject_lookalikes_and_escapes(path: str) -> None:
    """Sibling prefixes, dot-segment escapes, case variants and file neighbors stay uncovered."""
    assert not _manifest_covers(path, SYNTHETIC_MANIFEST)


def _workflow_script_refs() -> dict[str, list[str]]:
    """Map workflow file -> .github/scripts/... refs it contains."""
    refs: dict[str, list[str]] = {}
    pattern = re.compile(r"\.github/scripts/[A-Za-z0-9_./-]+")
    for workflow in sorted((ROOT / ".github" / "workflows").glob("*.yml")):
        found = sorted(set(pattern.findall(workflow.read_text(encoding="utf-8"))))
        if found:
            refs[str(workflow.relative_to(ROOT))] = found
    return refs


def test_workflow_script_refs_resolve_via_overlay_manifest_or_allowlist() -> None:
    """Workflow script refs must resolve to overlay-owned or allowlisted adopter files.

    An untracked installed-overlay script that a workflow references but the
    overlay manifest does not provide (and that is not an allowlisted adopter
    file) is invisible drift: the ref is unresolved at runtime.
    """
    manifest = _load_overlay_manifest()
    tracked = set(_tracked())
    refs = _workflow_script_refs()
    assert refs, "expected workflow .github/scripts refs to validate"
    unresolved: list[str] = []
    for workflow, paths in refs.items():
        for path in paths:
            folded = _folded(path)
            allowed_adopter = _adopter_owned_in_factory_dir(folded)
            in_manifest = _manifest_covers(path, manifest)
            tracked_file = path in tracked
            if allowed_adopter:
                # Adopter-owned allowlisted files must actually be tracked.
                if not tracked_file:
                    unresolved.append(f"{workflow}: {path} (allowlisted but not tracked)")
                continue
            if in_manifest:
                continue
            unresolved.append(f"{workflow}: {path} (not in overlay manifest and not allowlisted)")
    assert unresolved == []

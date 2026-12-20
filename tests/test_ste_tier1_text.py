"""ASD-STE100 check for Comic Pile Tier 1 text (#7434).

Pinned Vale 3.32.0 + the vendored vale-cli/STE style in ``tools/vale``. Every
file in ``TIER1_FILES`` must have zero findings. The CI docs-code-paths job
installs the pinned binary (checksum-checked) before this test runs, and the
test itself makes no network calls. Locally the test skips when ``vale`` is not
on PATH; in CI (``CI`` is set) a missing binary fails the test instead.

Tier 2 text (design rationale, history, issue discussion) is never checked
here. Add a Tier 1 file to ``TIER1_FILES`` only after its text passes.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
from pathlib import Path
from typing import Any

import pytest

ROOT = Path(__file__).resolve().parents[1]
VALE_DIR = ROOT / "tools" / "vale"
VALE_CONFIG = VALE_DIR / ".vale.ini"
VALE_VERSION = "3.32.0"
VALE_SHA256_AMD64 = "2ef171fe912ba94b3d0c41460920140484704c78d5fcb21207b7279938124252"
CI_WORKFLOW = ROOT / ".github" / "workflows" / "ci.yml"

TIER1_FILES: tuple[str, ...] = (
    ".agents/skills/github-issue-kanban/SKILL.md",
    ".agents/skills/e2e-chromium-regression/SKILL.md",
    ".agents/skills/deslopify-ui/SKILL.md",
    "docs/ISSUE_EXECUTION_PROTOCOL.md",
)


def _vale_binary() -> str:
    found = shutil.which("vale")
    if found:
        return found
    if os.environ.get("CI"):
        pytest.fail(
            f"vale not found on PATH in CI: the pinned Vale {VALE_VERSION} install step "
            "in .github/workflows/ci.yml must run before this test"
        )
    pytest.skip(f"vale {VALE_VERSION} is not installed (see tools/vale/NOTICE)")


def _run_vale(*paths: Path) -> tuple[int, dict[str, list[dict[str, Any]]]]:
    proc = subprocess.run(
        [_vale_binary(), f"--config={VALE_CONFIG}", "--output=JSON", *map(str, paths)],
        capture_output=True,
        check=False,
    )
    assert proc.returncode in (0, 1), f"vale failed to run: {proc.stderr.decode()[:300]}"
    data: dict[str, list[dict[str, Any]]] = json.loads(proc.stdout) if proc.stdout.strip() else {}
    return proc.returncode, data


def _finding_lines(data: dict[str, list[dict[str, Any]]]) -> list[str]:
    return [
        f"{name}:{alert['Line']}: {alert['Check']}: {alert['Message']}"
        for name, alerts in sorted(data.items())
        for alert in alerts
    ]


def test_vale_binary_matches_the_pin() -> None:
    """The Vale on PATH is the pinned version."""
    proc = subprocess.run([_vale_binary(), "--version"], capture_output=True, check=True)
    assert proc.stdout.decode().strip() == f"vale version {VALE_VERSION}"


def test_ci_installs_the_pinned_vale() -> None:
    """CI and NOTICE record the same Vale version and checksum."""
    workflow = CI_WORKFLOW.read_text()
    assert f"vale_version={VALE_VERSION}" in workflow
    assert f"vale_sha256={VALE_SHA256_AMD64}" in workflow
    notice = (VALE_DIR / "NOTICE").read_text()
    assert f"Vale {VALE_VERSION}" in notice
    assert VALE_SHA256_AMD64 in notice


def test_vendored_style_has_no_ste_dictionary() -> None:
    """Only the STE style is vendored; no ASD dictionary content is in the repo."""
    styles = {path.name for path in (VALE_DIR / "styles").iterdir()}
    assert "STEDictionary" not in styles
    assert re.search(r"(?m)^BasedOnStyles = STE$", VALE_CONFIG.read_text())


def _style_module_imports() -> dict[str, list[str]]:
    """Map each style-local module import to the rule files that import it.

    A module name with a slash (for example ``STE/lib/ste``) is a file under
    ``tools/vale/styles``. A bare name (``text``, ``vale``) is built in.
    """
    imports: dict[str, list[str]] = {}
    for rule in sorted((VALE_DIR / "styles").rglob("*.yml")):
        for module in re.findall(r'import\("([^"]+)"\)', rule.read_text()):
            if "/" in module:
                imports.setdefault(module, []).append(rule.name)
    return imports


def test_vendored_style_imports_resolve_to_tracked_files() -> None:
    """Every style-local module that a rule imports exists and is in git.

    A file that is present on disk but ignored by git passes Vale locally and
    is absent in CI, so the check also asks git which files it tracks.
    """
    imports = _style_module_imports()
    assert imports, "expected the STE rules to import STE/lib/ste"
    tracked = set(
        subprocess.run(
            ["git", "ls-files", "--", "tools/vale/styles"],
            cwd=ROOT,
            capture_output=True,
            check=True,
            text=True,
        ).stdout.split()
    )
    problems = []
    for module, rules in sorted(imports.items()):
        relative = f"tools/vale/styles/{module}.tengo"
        if not (ROOT / relative).is_file():
            problems.append(f"{relative} is missing (imported by {', '.join(rules)})")
        elif relative not in tracked:
            problems.append(f"{relative} is not tracked by git (imported by {', '.join(rules)})")
    assert not problems, "\n".join(problems)


@pytest.mark.parametrize("relative", TIER1_FILES)
def test_tier1_file_has_no_ste_findings(relative: str) -> None:
    """Each Tier 1 file has zero findings under the pinned STE style."""
    path = ROOT / relative
    assert path.is_file(), f"{relative} is listed as Tier 1 but does not exist"
    code, data = _run_vale(path)
    findings = _finding_lines(data)
    assert findings == [], f"STE findings in {relative}:\n" + "\n".join(findings)
    assert code == 0


@pytest.mark.parametrize(
    ("text", "check"),
    [
        ("The worker finishes; the reviewer checks.", "STE.Semicolons"),
        ("The worker doesn't stop.", "STE.Contractions"),
        ("The filter must be replaced each year.", "STE.Passive"),
        ("A worker is making the item now.", "STE.Tenses"),
    ],
)
def test_check_rejects_each_violation_kind(tmp_path: Path, text: str, check: str) -> None:
    """The check is not vacuous: each control text produces its finding."""
    control = tmp_path / "control.md"
    control.write_text(text + "\n")
    code, data = _run_vale(control)
    checks = {alert["Check"] for alerts in data.values() for alert in alerts}
    assert code != 0, f"vale passed a violating control for {check}"
    assert check in checks, f"expected {check} in findings, got {sorted(checks)}"

"""Guard fork CI trust boundaries, read-only builds, and summary truthfulness."""

from __future__ import annotations

import re
import subprocess
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[1]
CI_WORKFLOW = ROOT / ".github" / "workflows" / "ci.yml"
RUST_WORKFLOW = ROOT / ".github" / "workflows" / "rust-roll.yml"
E2E_WORKFLOW = ROOT / ".github" / "workflows" / "e2e-chromium-regression.yml"

# Jobs that genuinely consume the CI image build: the container's
# image-ref and the /opt/ci-assets payload inside it. ui-audit, the
# Python lint/type jobs, and the vitest aggregator (frontend-unit-tests)
# install their own toolchains and are decoupled from the build (see
# test_decoupled_jobs_need_only_factory_scope and
# test_vitest_aggregator_runs_without_the_ci_image).
BUILD_DEPENDENT_JOBS = (
    "frontend-typecheck",
    "frontend-unit-test-shards",
)
CONTAINER_BUILD_DEPENDENT_JOBS = BUILD_DEPENDENT_JOBS
FULL_PATH_REQUIRED_JOBS = (
    "build",
    "build-fork",
    "native-rust-roll",
    "rust-ingress",
    "workflow-guards",
    "test-determinism-guard",
    "docs-code-paths",
    "script-guards",
    "anti-slop",
    "frontend-typecheck",
    "python-lint",
    "python-typecheck",
    "frontend-unit-test-shards",
    "frontend-unit-tests",
    "production-runtime-migrations",
)


def _workflow(path: Path) -> dict:
    """Load a workflow YAML document from the trusted checkout."""
    data = yaml.safe_load(path.read_text(encoding="utf-8"))
    assert isinstance(data, dict)
    return data


def _expand_steps(steps: list[dict]) -> list[dict]:
    """Expand local composite action references into their inner steps."""
    expanded: list[dict] = []
    for step in steps:
        expanded.append(step)
        uses = step.get("uses")
        if isinstance(uses, str) and uses.startswith("./.github/actions/"):
            action = _workflow(ROOT / uses[2:] / "action.yml")
            runs = action.get("runs") or {}
            inner = runs.get("steps") or []
            expanded.extend(_expand_steps(inner))
    return expanded


def _steps(job: dict) -> list[dict]:
    """Return the effective steps of a workflow job, including composite actions."""
    steps = job.get("steps") or []
    assert isinstance(steps, list)
    return _expand_steps(steps)


def _run_commands(job: dict) -> str:
    """Concatenate the shell commands of a workflow job."""
    return "\n".join(str(step.get("run", "")) for step in _steps(job))


def test_ci_never_runs_fork_code_with_a_privileged_trigger() -> None:
    """CI uses pull_request only, never pull_request_target with a write token."""
    workflow = _workflow(CI_WORKFLOW)
    triggers = workflow.get(True) or workflow.get("on") or {}
    assert "pull_request" in triggers
    assert "pull_request_target" not in triggers
    assert workflow["permissions"] == {"contents": "read"}


def test_fork_build_is_read_only_and_cannot_publish() -> None:
    """Fork code builds without registry credentials; internal publishing remains."""
    jobs = _workflow(CI_WORKFLOW)["jobs"]
    fork = jobs["build-fork"]
    fork_if = str(fork["if"])
    assert "github.event_name == 'pull_request'" in fork_if
    assert "github.event.pull_request.head.repo.full_name != github.repository" in fork_if
    assert fork["permissions"] == {"contents": "read"}
    fork_builds = [
        step for step in _steps(fork) if "build-push-action" in str(step.get("uses", ""))
    ]
    assert len(fork_builds) == 1
    assert fork_builds[0]["with"]["push"] is False
    serialized_fork = str(fork)
    assert "secrets." not in serialized_fork
    assert "login-action" not in serialized_fork
    assert "packages" not in serialized_fork

    trusted = jobs["build"]
    trusted_if = str(trusted["if"])
    assert "github.event_name != 'pull_request'" in trusted_if
    assert "github.event.pull_request.head.repo.full_name == github.repository" in trusted_if
    assert trusted["permissions"]["packages"] == "write"
    trusted_builds = [
        step for step in _steps(trusted) if "build-push-action" in str(step.get("uses", ""))
    ]
    assert any(step.get("with", {}).get("push") is True for step in trusted_builds)
    assert "${{ github.sha }}" in str(trusted_builds[0]["with"]["tags"])
    assert any("login-action" in str(step.get("uses", "")) for step in _steps(trusted))


def test_build_trust_boundary_is_repository_event_not_identity() -> None:
    """Trust is derived from the head repository relationship, not author text."""
    jobs = _workflow(CI_WORKFLOW)["jobs"]
    for name in ("build", "build-fork"):
        condition = str(jobs[name]["if"])
        assert "github.event.pull_request.head.repo.full_name" in condition
        assert "github.repository" in condition
        for forbidden in (
            "user.login",
            "github.actor",
            "pull_request.body",
            "pull_request.title",
        ):
            assert forbidden not in condition


@pytest.mark.parametrize("name", BUILD_DEPENDENT_JOBS)
def test_build_dependent_jobs_run_for_a_fork_image(name: str) -> None:
    """Checks gated on the image build still execute for a read-only fork build."""
    job = _workflow(CI_WORKFLOW)["jobs"][name]
    needs = job["needs"]
    assert "build" in needs
    assert "build-fork" in needs
    condition = str(job["if"])
    assert "always()" in condition
    assert "needs.build-fork.result == 'success'" in condition
    checkouts = [step for step in _steps(job) if "actions/checkout" in str(step.get("uses", ""))]
    assert checkouts
    assert all(step.get("with", {}).get("persist-credentials") is False for step in checkouts)


@pytest.mark.parametrize("name", CONTAINER_BUILD_DEPENDENT_JOBS)
def test_fork_container_jobs_install_their_own_toolchain(name: str) -> None:
    """Container jobs never consume the privileged image ref on a fork PR."""
    job = _workflow(CI_WORKFLOW)["jobs"][name]
    image = str(job["container"]["image"])
    assert "needs.build.outputs.image-ref ||" in image
    toolchains = [
        step for step in _steps(job) if step.get("uses") == "./.github/actions/fork-ci-toolchain"
    ]
    assert len(toolchains) == 1
    toolchain_if = str(toolchains[0]["if"])
    assert "github.event_name == 'pull_request'" in toolchain_if
    assert "head.repo.full_name != github.repository" in toolchain_if


def test_vitest_aggregator_runs_without_the_ci_image() -> None:
    """The blob-report aggregator merges reports; it must not pay the image.

    Sampled Dec 2026 runs put Initialize containers at 18-31s of the
    aggregator's 40-56s wall, while the merge (1-2s), the shard download
    (0-2s) and the script audits (3s) were already fast. The aggregator
    never builds or renders the frontend, so it runs on the plain runner
    with its own Node/pnpm toolchain (the ui-audit pattern) and keeps the
    exact failure semantics: same needs/if gate (a shard failure still
    skips the aggregator, which CI Summary treats as not-success, and a
    build failure still skips it), the same exactly-three-blobs check
    (missing reports still fail here), and the same merge/audit commands.
    The container jobs that genuinely build the frontend keep the
    Node-only assert proving #6751.
    """
    jobs = _workflow(CI_WORKFLOW)["jobs"]
    job = jobs["frontend-unit-tests"]
    assert "container" not in job
    assert "secrets." not in str(job)
    assert "ghcr.io" not in str(job)
    assert "ci-assets" not in str(job)
    assert job["needs"] == ["factory-scope", "build", "build-fork", "frontend-unit-test-shards"]
    condition = str(job["if"])
    assert "always()" in condition
    assert "needs.factory-scope.outputs.frontend != 'false'" in condition
    assert "needs.frontend-unit-test-shards.result == 'success'" in condition
    assert "needs.build.result == 'success'" in condition
    assert "needs.build-fork.result == 'success'" in condition

    uses = [str(step.get("uses", "")) for step in _steps(job)]
    assert any("actions/setup-node" in use for use in uses)
    assert any("actions/cache" in use for use in uses)
    assert not any("fork-ci-toolchain" in use for use in uses)
    checkouts = [step for step in _steps(job) if "actions/checkout" in str(step.get("uses", ""))]
    assert checkouts
    assert all(step.get("with", {}).get("persist-credentials") is False for step in checkouts)

    commands = _run_commands(job)
    assert "corepack enable" in commands
    assert "pnpm install --frozen-lockfile --filter frontend" in commands
    assert "command -v cargo" not in commands
    assert "static/react" not in commands
    # Missing reports must still fail: exactly three blob files required.
    assert "test \"$(find frontend/.vitest-reports -name 'blob-*.json' | wc -l)\" -eq 3" in commands
    assert "vitest run --merge-reports=.vitest-reports" in commands
    for audit in (
        "pnpm --filter frontend run test:style-audit",
        "pnpm --filter frontend run test:sitemap",
        "pnpm --filter frontend run test:seo-launch",
        "pnpm --filter frontend run audit:style",
    ):
        assert audit in commands, audit

    downloads = [
        step for step in _steps(job) if "actions/download-artifact" in str(step.get("uses", ""))
    ]
    assert len(downloads) == 1
    assert downloads[0]["with"]["pattern"] == "vitest-blob-${{ github.sha }}-*"
    assert downloads[0]["with"]["path"] == "frontend/.vitest-reports"
    assert downloads[0]["with"]["merge-multiple"] is True

    # The #6751 Node-only proof is not weakened: the jobs that build or
    # test the frontend in the CI image still assert it.
    for name in BUILD_DEPENDENT_JOBS:
        assert "command -v cargo" in _run_commands(jobs[name]), name
        assert "needs.build.outputs.image-ref ||" in str(jobs[name]["container"]["image"]), name


def test_ci_runs_no_playwright() -> None:
    """Browser tests run nightly only, never in pull request or push workflows."""
    playwright_markers = ("playwright", "audit:ui")
    for workflow_path in sorted((ROOT / ".github" / "workflows").glob("*.yml")):
        workflow = _workflow(workflow_path)
        on = workflow.get("on") or workflow.get(True) or {}
        triggers = set(on) if isinstance(on, (dict, list)) else {str(on)}
        if not ({"pull_request", "push"} & triggers):
            continue
        for job_name, job in (workflow.get("jobs") or {}).items():
            for step in _steps(job):
                blob = f"{step.get('uses', '')}\n{step.get('run', '')}".lower()
                for marker in playwright_markers:
                    assert marker not in blob, (
                        f"{workflow_path.name}:{job_name} runs Playwright on PR/push ({marker})"
                    )


def test_rendered_audit_runs_nightly_without_privileged_access() -> None:
    """The nightly rendered audit keeps its unprivileged browser-test contract."""
    workflow = _workflow(E2E_WORKFLOW)
    on = workflow.get("on") or workflow.get(True) or {}
    triggers = set(on) if isinstance(on, (dict, list)) else {str(on)}
    assert "pull_request" not in triggers
    assert "push" not in triggers

    job = workflow["jobs"]["rendered-audit"]
    assert job["runs-on"] == "ubuntu-24.04"
    serialized = str(job)
    assert "secrets." not in serialized
    assert "ghcr.io" not in serialized

    commands = _run_commands(job)
    assert "pnpm install --frozen-lockfile" in commands
    assert "pnpm --filter frontend exec playwright install chromium" in commands
    assert "pnpm run audit:ui" in commands


def test_decoupled_jobs_need_only_factory_scope() -> None:
    """The Python lint/type jobs consume no upstream output.

    They install their own toolchains (astral-sh/setup-uv plus the locked environment for ruff/ty), so waiting
    on the Docker image build or rust-ingress was pure serialization. CI
    Summary still requires their success on the full path, and the
    factory-scope gate still skips them on the factory-only fast path and
    runs them for fork pull requests.
    """
    jobs = _workflow(CI_WORKFLOW)["jobs"]
    for name in ("python-lint", "python-typecheck"):
        job = jobs[name]
        assert job["needs"] == ["factory-scope"], name
        assert "needs.factory-scope.outputs.fast_only != 'true'" in str(job["if"]), name
    python_commands = {
        "python-lint": "uv run --frozen ruff check .",
        "python-typecheck": "uv run --frozen ty check --error-on-warning",
    }
    for name, command in python_commands.items():
        job = jobs[name]
        assert "container" not in job, name
        assert "secrets." not in str(job), name
        uses = [str(step.get("uses", "")) for step in _steps(job)]
        assert any("astral-sh/setup-uv" in use for use in uses), name
        assert command in _run_commands(job), name


def test_no_job_waits_on_the_ingress_artifact() -> None:
    """vercel.json is read from each job's own exact-SHA checkout.

    rust-ingress uploaded only the unmodified checked-out vercel.json, so
    the static-ingress artifact round trip bought no integrity the checkout
    does not already provide: rust-ingress still validates the file in its
    own job and CI Summary still requires that job. The image builds
    likewise consume nothing from rust-ingress or the guard jobs; the
    guards gate the summary verdict directly.
    """
    assert "static-ingress" not in CI_WORKFLOW.read_text(encoding="utf-8")
    jobs = _workflow(CI_WORKFLOW)["jobs"]
    for name in ("build", "build-fork"):
        assert jobs[name]["needs"] == ["factory-scope"], name
    for name in (
        "frontend-typecheck",
        "frontend-unit-test-shards",
        "frontend-unit-tests",
    ):
        needs = jobs[name]["needs"]
        assert isinstance(needs, list), name
        assert "rust-ingress" not in needs, name


def test_rust_backend_checks_run_on_fork_pull_requests() -> None:
    """Rust unit and integration tests run read-only inside the required CI gate.

    #5678 showed that a standalone pull_request trigger stays visible but can be
    ignored by a green CI Summary. The suite is therefore a reusable workflow
    invoked by ci.yml's native-rust-roll job; fork PRs still get read-only
    permissions, no secrets, and a current-commit checkout.
    """
    workflow = _workflow(RUST_WORKFLOW)
    triggers = workflow.get(True) or workflow.get("on") or {}
    assert "workflow_call" in triggers
    assert "pull_request" not in triggers
    assert "pull_request_target" not in triggers
    assert workflow["permissions"] == {"contents": "read"}
    # Every Rust job (lint, test shards, release build) is part of the one
    # required result, so each must hold the same fork-safety guarantees.
    assert workflow["jobs"]
    for name, job in workflow["jobs"].items():
        assert "head.repo.full_name" not in str(job.get("if", "")), name
        assert "secrets." not in str(job), name
        checkouts = [
            step for step in _steps(job) if "actions/checkout" in str(step.get("uses", ""))
        ]
        assert checkouts, name
        assert all(
            "github.event.pull_request.head.sha || github.sha" in str(step.get("with", {}))
            for step in checkouts
        ), name

    caller = _workflow(CI_WORKFLOW)["jobs"]["native-rust-roll"]
    assert caller["uses"] == "./.github/workflows/rust-roll.yml"
    assert "factory-scope" in caller["needs"]
    assert "fast_only != 'true'" in str(caller["if"])
    assert "secrets." not in str(caller)


def test_ci_summary_covers_every_full_path_job() -> None:
    """A new full-path job cannot go unaccounted for in the CI Summary gate."""
    jobs = set(_workflow(CI_WORKFLOW)["jobs"])
    expected = set(FULL_PATH_REQUIRED_JOBS) | {
        "factory-scope",
        "factory-fast-contracts",
        "check-all-jobs",
    }
    assert jobs == expected


def test_every_ci_runner_job_has_an_explicit_timeout() -> None:
    """Every runner job bounds itself instead of GitHub's 360-minute default.

    A reusable-workflow caller job (``uses:``) cannot carry
    ``timeout-minutes`` at all, so the called workflow's runner jobs are
    pinned instead: the bound lives where the runner is.
    """
    jobs = _workflow(CI_WORKFLOW)["jobs"]
    for name, job in jobs.items():
        if "uses" in job:
            continue
        timeout = job.get("timeout-minutes")
        assert isinstance(timeout, int) and timeout > 0, name
    for name, job in _workflow(RUST_WORKFLOW)["jobs"].items():
        timeout = job.get("timeout-minutes")
        assert isinstance(timeout, int) and timeout > 0, name


def test_rust_test_archive_compiles_once_through_sccache() -> None:
    """Only the one archive build compiles through sccache, degrading safely.

    Shards no longer compile: they run the prebuilt nextest archive, so the
    archive build is the only Rust test job that compiles and the only one
    carrying the sccache wrapper. Clippy and the release build keep compiling
    unwrapped. The wrapper env is set only when the sccache setup step
    succeeded, so a cache/tooling failure degrades to a plain compile instead
    of failing the required Rust gate; sccache's GitHub-Actions backend keys
    entries by its own compile-unit hashing inside GitHub's branch-scoped
    cache, so no action-level cache key can serve stale artifacts across
    unrelated changes.
    """
    workflow = _workflow(RUST_WORKFLOW)
    jobs = workflow["jobs"]
    build_job = jobs["rust-build-test-archive"]
    commands = _run_commands(build_job)
    steps = _steps(build_job)
    setups = [
        step
        for step in steps
        if str(step.get("uses", "")).startswith("mozilla-actions/sccache-action@")
    ]
    assert len(setups) == 1
    assert setups[0].get("continue-on-error") is True
    assert 'echo "SCCACHE_GHA_ENABLED=true" >> "$GITHUB_ENV"' in commands
    assert 'echo "RUSTC_WRAPPER=sccache" >> "$GITHUB_ENV"' in commands
    env_step = next(step for step in steps if "RUSTC_WRAPPER=sccache" in str(step.get("run", "")))
    assert str(env_step.get("if", "")) == "steps.sccache.outcome == 'success'"

    workflow_env = workflow.get("env") or {}
    assert "RUSTC_WRAPPER" not in workflow_env
    assert "SCCACHE_GHA_ENABLED" not in workflow_env
    for name, job in jobs.items():
        if name == "rust-build-test-archive":
            continue
        assert "sccache" not in str(job).lower(), name
        assert "RUSTC_WRAPPER" not in str(job), name


def test_rust_test_shards_run_the_shared_archive() -> None:
    """Shards consume one build's archive and never compile the workspace.

    The archive build is unconditional, so a failed build fails the required
    Rust gate instead of being skipped past. The shard matrix matches the
    shard count the assignment uses, and the build's completeness check makes
    a dropped test a hard failure rather than a silent gap.
    """
    jobs = _workflow(RUST_WORKFLOW)["jobs"]
    build_job = jobs["rust-build-test-archive"]
    assert "if" not in build_job
    build_commands = _run_commands(build_job)
    assert "cargo nextest archive --workspace --locked --all-targets" in build_commands
    archive_step = next(
        step for step in _steps(build_job) if step.get("name") == "Build the nextest test archive"
    )
    archive_command = str(archive_step["run"])
    assert re.search(r"^\s*cargo nextest archive [^\n]* --zstd-long(?:\s|$)", archive_command, re.M)
    assert "DISCOVERED_TEST_NAMES" in build_commands
    # Picker (#8022): policy from the trusted base, full suite on any doubt,
    # and a literal diff proving shards cover the picked list exactly once.
    assert "trusted-picker.py" in build_commands
    assert "running the full server suite" in build_commands
    assert (
        'diff -u "$RUNNER_TEMP/selected-tests.sorted.txt" '
        '"$RUNNER_TEMP/all-shard-tests.sorted.txt"' in build_commands
    )
    # The archive is shipped to every shard: keep its payload to the test
    # binaries' code and symbols instead of debug info, and do not re-deflate
    # an already zstd-compressed archive on upload.
    build_env = build_job.get("env") or {}
    assert build_env.get("CARGO_PROFILE_DEV_DEBUG") == "0"
    assert build_env.get("CARGO_PROFILE_TEST_DEBUG") == "0"
    upload = next(
        step for step in _steps(build_job) if "upload-artifact" in str(step.get("uses", ""))
    )
    assert upload["with"]["compression-level"] == 0
    assert "${{ runner.temp }}/discovered-tests.sorted.txt" in upload["with"]["path"]

    shard_job = jobs["rust-test"]
    assert shard_job["needs"] == ["rust-build-test-archive"]
    commands = _run_commands(shard_job)
    shard_count_match = re.search(r"--shard-count\s+(\d+)", commands)
    assert shard_count_match is not None
    shard_count = int(shard_count_match.group(1))
    assert shard_job["strategy"]["matrix"]["shard"] == list(range(1, shard_count + 1))
    assert "cargo nextest list" not in commands
    assert "--workspace" not in commands
    assert "cargo nextest run --archive-file" in commands
    assert "actions/download-artifact" in str(_steps(shard_job))
    uses = [str(step.get("uses", "")) for step in _steps(shard_job)]
    assert not any("rust-cache" in use or "sccache-action" in use for use in uses)


def test_contributor_ci_guards_are_executed_by_ci() -> None:
    """The guard suite itself must gate CI, not just be linted or type-checked."""
    job = _workflow(CI_WORKFLOW)["jobs"]["workflow-guards"]
    commands = _run_commands(job)
    assert "uv run --frozen python -m pytest" in commands
    assert "tests/test_contributor_ci.py" in commands


@pytest.mark.parametrize("fork", [False, True])
@pytest.mark.parametrize("failed", [None, *FULL_PATH_REQUIRED_JOBS])
def test_ci_summary_requires_real_checks(fork: bool, failed: str | None) -> None:
    """Execute the actual summary shell for each build path and failed gate."""
    jobs = _workflow(CI_WORKFLOW)["jobs"]
    results = dict.fromkeys(jobs["check-all-jobs"]["needs"], "success")
    active_build = "build-fork" if fork else "build"
    inactive_build = "build" if fork else "build-fork"
    results[active_build] = "success"
    results[inactive_build] = "skipped"
    should_fail = failed is not None and failed != inactive_build
    if should_fail:
        assert failed is not None
        results[failed] = "failure"
    summary_steps = [step for step in _steps(jobs["check-all-jobs"]) if step.get("run")]
    assert len(summary_steps) == 1
    shell = str(summary_steps[0]["run"])
    shell = shell.replace("${{ inputs.fast_only }}", "false")
    shell = shell.replace("${{ inputs.scope }}", "full")
    for area in ("factory", "frontend", "rust"):
        shell = shell.replace("${{ inputs." + area + " }}", "true")
    shell = re.sub(
        r"\$\{\{ inputs\.([a-z_]+)_result }}",
        lambda match: results.get(match[1].replace("_", "-"), "success"),
        shell,
    )
    result = subprocess.run(["bash", "-c", shell], capture_output=True, text=True, check=False)
    assert result.returncode == (1 if should_fail else 0), result.stdout + result.stderr

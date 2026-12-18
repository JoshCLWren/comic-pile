"""Check the production CLI installer without network calls or real delays."""

import os
import subprocess
from pathlib import Path

import pytest

INSTALL = Path(__file__).resolve().parents[1] / ".github/scripts/install-vercel-cli.sh"
NOT_FOUND = "npm error 404 Not Found - GET https://registry.npmjs.org/"
TARBALL_404 = NOT_FOUND + "ws/-/ws-8.23.4.tgz - Not found"


@pytest.mark.parametrize(
    ("results", "expected_status", "delays"),
    [
        ([TARBALL_404, "ok"], 0, ["30"]),
        ([TARBALL_404] * 3, 17, ["30", "90"]),
        ([NOT_FOUND + "vercel - Not found"], 17, []),
        (["npm error code EINTEGRITY"], 17, []),
    ],
)
def test_cli_install_retries_only_missing_tarballs(
    tmp_path: Path, results: list[str], expected_status: int, delays: list[str]
) -> None:
    """Preserve the pinned CLI and fail closed unless its tarball retry succeeds."""
    (tmp_path / "results").write_text("\n".join(results) + "\n")
    for name, body in {
        "npm": """echo "$*" >> calls
result=$(sed -n "$(wc -l < calls)p" results)
echo "$result"
[ "$result" = ok ] || exit 17
""",
        "sleep": 'echo "$1" >> delays\n',
    }.items():
        shim = tmp_path / name
        shim.write_text("#!/bin/sh\n" + body)
        shim.chmod(0o755)

    run = subprocess.run(
        ["bash", str(INSTALL), "58.1.0"],
        cwd=tmp_path,
        env={**os.environ, "PATH": f"{tmp_path}:{os.environ['PATH']}"},
        check=False,
    )
    assert run.returncode == expected_status
    calls = (tmp_path / "calls").read_text().splitlines()
    assert calls == ["install --global vercel@58.1.0"] * len(results)
    recorded = tmp_path / "delays"
    assert (recorded.read_text().splitlines() if recorded.exists() else []) == delays

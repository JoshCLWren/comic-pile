#!/usr/bin/env python3
"""Pick the server tests a change must run; doubt runs everything (#8022).

Selection, for a change confined to known server modules:

- unit tests of each changed module and of modules that reference it
  (``crate::<module>`` in their source);
- integration tests whose test-binary name carries a changed or dependent
  module token;
- a short fixed smoke set (sign in, roll, rate, queue).

Anything else is ``full``: migrations, the database layer, auth, config,
ingress, crate roots, test support, build files, unknown paths, a changed
module with no discoverable tests, or a missing smoke category. Non-server
areas (website, docs, file-size lists, factory) add nothing, matching
``factory_ci_scope.classify``.

CI runs this script from the trusted base revision, never from the pull
request, so a change cannot weaken its own gate. Until the picker exists on
the base, CI runs the full suite.
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rust_test_shards import parse_list_output

FULL = "full"
SRC = "native/roll-service/src/"
TESTS = "native/roll-service/tests/"

# Shared foundations: a change here can move any test, so run everything.
BROAD_MODULES = frozenset({
    "auth", "config", "db", "ingress", "lib", "main", "api_error",
    "test_support", "routes", "router",
})
BROAD_PREFIXES = (
    "native/migrate/", "native/contracts/", "api/",
    SRC + "db/", SRC + "auth/", SRC + "routes/",
)
IGNORED_PREFIXES = ("frontend/", "docs/", ".file-size-baseline/")

# Smoke categories: name substrings, two deterministic picks each.
SMOKE = {
    "sign in": ("sign_in", "login"),
    "roll": ("roll_again", "fresh_roll"),
    "rate": ("rating", "_rate_"),
    "queue": ("queue",),
}


def _module_of(path: str) -> str | None:
    """Top-level server module owning a source path, else None."""
    if path.startswith(SRC) and path.endswith(".rs"):
        rest = path[len(SRC):]
        head = rest.split("/", 1)[0]
        return head[:-3] if head.endswith(".rs") else head
    return None


def changed_modules(paths: list[str]) -> frozenset[str] | None:
    """Changed server modules, or None when the change must run full.

    Test-file changes map to the module token in the file name. Paths in
    non-server areas are ignored; any other path is unknown impact.
    """
    modules: set[str] = set()
    for path in paths:
        if path.startswith(IGNORED_PREFIXES):
            continue
        if path.startswith(BROAD_PREFIXES):
            return None
        module = _module_of(path)
        if module is not None:
            if module in BROAD_MODULES or "test_support" in path:
                return None
            modules.add(module)
            continue
        if path.startswith(TESTS) and path.endswith(".rs"):
            stem = Path(path).stem
            if "support" in stem or "fixture" in stem:
                return None
            modules.add(stem)
            continue
        return None
    return frozenset(modules) if modules else None


def dependents(modules: frozenset[str], root: Path) -> frozenset[str]:
    """Modules whose source references a changed module via ``crate::``."""
    found: set[str] = set()
    src = root / SRC
    if not src.is_dir():
        return frozenset()
    patterns = {
        module: re.compile(rf"\bcrate::{re.escape(module)}\b")
        for module in modules
    }
    for file in src.rglob("*.rs"):
        owner = _module_of(file.relative_to(root).as_posix())
        if owner is None or owner in modules or owner in found:
            continue
        text = file.read_text(encoding="utf-8", errors="replace")
        if any(pattern.search(text) for pattern in patterns.values()):
            found.add(owner)
    return frozenset(found)


def _tokens(name: str) -> set[str]:
    return set(re.split(r"[^a-z0-9]+", name.lower())) - {""}


def pick(
    paths: list[str],
    pairs: list[tuple[str, str]],
    root: Path,
) -> tuple[list[str], list[str]]:
    """Return (selected test names, report lines); full set on any doubt."""
    all_names = sorted({name for _, name in pairs})
    modules = changed_modules(paths)
    if modules is None:
        return all_names, [f"full suite: broad, shared or unknown impact "
                            f"({len(all_names)} tests)"]
    deps = dependents(modules, root)
    wanted = modules | deps
    selected: set[str] = set()
    reasons: dict[str, str] = {}
    for binary, name in pairs:
        head = name.split("::", 1)[0]
        if head in wanted:
            selected.add(name)
            reasons.setdefault(name, f"module {head}")
            continue
        binary_tokens = _tokens(binary)
        hit = wanted & binary_tokens
        if hit:
            selected.add(name)
            reasons.setdefault(name, f"integration binary for {sorted(hit)[0]}")
    # A changed module with no discoverable tests is unknown impact.
    covered = {name.split("::", 1)[0] for name in selected}
    binary_covered = set()
    for binary, name in pairs:
        if name in selected:
            binary_covered |= _tokens(binary)
    for module in modules:
        if module not in covered and module not in binary_covered:
            return all_names, [f"full suite: no tests discovered for "
                                f"changed module {module}"]
    for category, needles in SMOKE.items():
        hits = sorted(
            name for name in all_names
            if any(needle in name for needle in needles)
        )
        if not hits:
            return all_names, [f"full suite: smoke category {category} "
                                f"has no test"]
        for name in hits[:2]:
            selected.add(name)
            reasons.setdefault(name, f"smoke: {category}")
    report = [
        f"changed modules: {', '.join(sorted(modules))}",
        f"dependent modules: {', '.join(sorted(deps)) or 'none'}",
        f"selected {len(selected)} of {len(all_names)} server tests",
    ]
    report += [f"  {name} ({reasons[name]})" for name in sorted(selected)]
    return sorted(selected), report


def main() -> int:
    """CLI: write picked test names and print the report."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--changed", required=True,
                        help="null-delimited changed paths file")
    parser.add_argument("--list-json", required=True,
                        help="cargo nextest list --message-format json output")
    parser.add_argument("--root", default=".", help="repository root")
    parser.add_argument("--out", required=True,
                        help="write selected test names here, one per line")
    args = parser.parse_args()
    data = Path(args.changed).read_bytes()
    paths = [value.decode("utf-8") for value in data.split(b"\0") if value]
    pairs = parse_list_output(Path(args.list_json).read_text(encoding="utf-8"))
    if not pairs:
        print("full suite: no tests discovered", file=sys.stderr)
        return 1
    selected, report = pick(paths, pairs, Path(args.root))
    Path(args.out).write_text(
        "".join(f"{name}\n" for name in selected), encoding="utf-8")
    print("\n".join(report))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

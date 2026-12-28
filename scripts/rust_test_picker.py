#!/usr/bin/env python3
"""Pick the server tests a pull request runs (#8022).

Selection:

- unit tests of each changed module and of modules that reference it
  (direct ``crate::<module>`` paths or grouped crate imports in their source);
- integration tests whose test-binary name carries a changed or dependent
  module token;
- a short fixed smoke set (sign in, roll, rate, queue).

Shared foundations (database layer, auth, crate roots) add their own tests but
not their dependents, which would be everything. Paths outside the server add
nothing. The full suite runs on main every three hours, on merge batches and on
manual runs, so a pull request does not repeat it.

CI runs this script from the trusted base revision, never from the pull
request, so a change cannot weaken its own gate.
"""
from __future__ import annotations

import argparse
import re
import sys
from collections.abc import Iterator
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rust_test_shards import parse_list_output

SRC = "native/roll-service/src/"
TESTS = "native/roll-service/tests/"
MIGRATIONS = "native/migrate/migrations/"

# Shared foundations: nearly everything references these.
BROAD_MODULES = frozenset({
    "auth", "config", "db", "ingress", "lib", "main", "api_error",
    "test_support", "routes", "router",
})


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


def changed_modules(paths: list[str]) -> frozenset[str]:
    """Server modules a change touches; test files map to their name token."""
    modules: set[str] = set()
    for path in paths:
        module = _module_of(path)
        if module is not None:
            modules.add(module)
        elif path.startswith("native/migrate/"):
            modules.add("migrate")
        elif path.startswith(TESTS) and path.endswith(".rs"):
            modules.add(Path(path).stem)
    return frozenset(modules)


def _grouped_imports(text: str) -> Iterator[str]:
    """Yield grouped crate import text, conservatively retaining comment tails."""
    for start in re.finditer(r"\bcrate\s*::\s*\{", text):
        tail = text[start.end():]
        tree = tail.partition(";")[0]
        # A semicolon in a comment is not the end of the import. Keep the
        # full suffix in this case: extra dependencies are safer than omissions.
        yield tail if "/*" in tree or "//" in tree else tree


def _commented_crate_path(text: str) -> bool:
    """A comment at a path token boundary can hide either import shape.

    Rust permits nested block comments. Instead of guessing where an
    ambiguous prefix ends, let the caller check the whole source for the
    module identifier. Extra dependent tests are safer than omissions.
    """
    return bool(re.search(r"\bcrate(?:\s*::)?\s*(?:/\*|//)", text))


_SQL_TABLE = re.compile(
    r"(?i)\b(?:table(?:\s+if\s+(?:not\s+)?exists)?|into|update|from|join|references|on)"
    r"\s+(?:only\s+)?(?:public\.)?([a-z_][a-z0-9_]*)"
)


def table_users(paths: list[str], root: Path) -> frozenset[str]:
    """Server modules and test files that query a table a migration touches."""
    tables: set[str] = set()
    for path in paths:
        file = root / path
        if path.startswith(MIGRATIONS) and file.is_file():
            tables.update(name.lower() for name in _SQL_TABLE.findall(file.read_text("utf-8")))
    if not tables:
        return frozenset()
    names = "|".join(sorted(map(re.escape, tables)))
    query = re.compile(rf"(?i)\b(?:from|join|into|update)\s+(?:public\.)?(?:{names})\b")
    users: set[str] = set()
    for folder in (root / SRC, root / TESTS):
        for file in folder.rglob("*.rs"):
            if query.search(file.read_text(encoding="utf-8", errors="replace")):
                relative = file.relative_to(root).as_posix()
                users.add(_module_of(relative) or file.stem)
    return frozenset(users)


def dependents(modules: frozenset[str], root: Path) -> frozenset[str]:
    """Modules whose source references a changed module via ``crate::``."""
    found: set[str] = set()
    src = root / SRC
    if not src.is_dir():
        return frozenset()
    direct = [
        re.compile(rf"\bcrate\s*::\s*{re.escape(module)}\b")
        for module in modules
    ]
    identifiers = [
        re.compile(rf"\b{re.escape(module)}\b") for module in modules
    ]
    for file in src.rglob("*.rs"):
        owner = _module_of(file.relative_to(root).as_posix())
        if owner is None or owner in modules or owner in found:
            continue
        text = file.read_text(encoding="utf-8", errors="replace")
        if (
            any(pattern.search(text) for pattern in direct)
            or any(
                pattern.search(tree)
                for tree in _grouped_imports(text)
                for pattern in identifiers
            )
            or (
                _commented_crate_path(text)
                and any(pattern.search(text) for pattern in identifiers)
            )
        ):
            found.add(owner)
    return frozenset(found)


def _binary_module_pattern(module: str) -> re.Pattern[str]:
    """Match a complete module name within an integration binary identifier."""
    compound = re.escape(module.lower()).replace("_", "[_-]")
    return re.compile(rf"(?<![a-z0-9]){compound}(?![a-z0-9])")


def pick(
    paths: list[str],
    pairs: list[tuple[str, str]],
    root: Path,
) -> tuple[list[str], list[str]]:
    """Return (selected test names, report lines)."""
    all_names = sorted({name for _, name in pairs})
    modules = changed_modules(paths)
    users = table_users(paths, root)
    deps = dependents((modules | users) - BROAD_MODULES, root)
    wanted = modules | deps | users
    selected: set[str] = set()
    reasons: dict[str, str] = {}
    binary_patterns = {
        module: _binary_module_pattern(module) for module in wanted
    }
    binary_matches = {
        binary: {module for module, pattern in binary_patterns.items()
                 if pattern.search(binary.lower())}
        for binary in {binary for binary, _ in pairs}
    }
    for binary, name in pairs:
        head = name.split("::", 1)[0]
        hits = binary_matches[binary]
        if head in wanted:
            selected.add(name)
            reasons.setdefault(name, f"module {head}")
        elif hits:
            selected.add(name)
            reasons.setdefault(name, f"integration binary for {sorted(hits)[0]}")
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
        f"changed modules: {', '.join(sorted(modules)) or 'none'}",
        f"dependent modules: {', '.join(sorted(deps)) or 'none'}",
        f"users of changed tables: {', '.join(sorted(users)) or 'none'}",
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

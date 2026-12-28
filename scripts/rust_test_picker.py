#!/usr/bin/env python3
"""Pick the server tests a pull request runs (#8022).

Selection:

- unit tests of each changed module and of modules that reference it
  (direct ``crate::<module>`` paths or grouped crate imports in their source);
- integration tests whose test-binary name carries a changed or dependent
  module token (including deeper submodule/fixture tokens);
- a short fixed smoke set (sign in, roll, rate, queue).

Migrations, shared DB/test-support/foundation modules, or unknown server
impact run the full suite. Paths outside the server add nothing. The full
suite runs on main every three hours, on merge batches and on manual runs,
so a pull request does not repeat it.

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


def _submodule_tokens(path: str) -> set[str]:
    """Deeper source module tokens for a server path (excluding top level)."""
    if not (path.startswith(SRC) and path.endswith(".rs")):
        return set()
    rest = path[len(SRC):]
    parts = rest[:-3].split("/")
    # drop top-level module; keep deeper components
    return {p for p in parts[1:] if p}


def _fixture_owner_binaries(path: str, root: Path) -> set[str]:
    """Top-level test binaries that reference a nested test fixture/helper."""
    if not (path.startswith(TESTS) and path.endswith(".rs")):
        return set()
    rel = path[len(TESTS):]
    if "/" not in rel:
        return set()
    name = Path(path).stem
    rel_path = rel  # e.g. fixtures/affinity/wolverine_65.rs
    owners: set[str] = set()
    tests_dir = root / TESTS
    if not tests_dir.is_dir():
        return owners
    for candidate in tests_dir.glob("*.rs"):
        try:
            text = candidate.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        if rel_path in text or name in text:
            owners.add(candidate.stem)
    return owners


def _full_suite_reason(paths: list[str], root: Path) -> str | None:
    """Reason to run the full server suite, or None if narrow selection is safe."""
    for path in paths:
        if path.startswith("native/migrate/"):
            continue  # table_users picks the code that queries the changed tables
        module = _module_of(path)
        if module is not None:
            if module in BROAD_MODULES:
                return f"shared foundation module: {module}"
            continue
        if path.startswith(TESTS) and path.endswith(".rs"):
            rel = path[len(TESTS):]
            if "/" in rel:
                # nested fixture/helper: full suite unless we can prove an owner
                if not _fixture_owner_binaries(path, root):
                    return f"unmapped test fixture/helper: {path}"
                continue
            # top-level integration test file is mappable
            continue
        if path.startswith(("native/", "api/")):
            return f"unknown server impact: {path}"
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
            rel = path[len(TESTS):]
            if "/" in rel:
                # keep stem as a hint; owner resolution happens in pick()
                modules.add(Path(path).stem)
            else:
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


def _split_tokens(name: str) -> set[str]:
    return {t for t in re.split(r"[^a-z0-9]+", name.lower()) if t}


def pick(
    paths: list[str],
    pairs: list[tuple[str, str]],
    root: Path,
) -> tuple[list[str], list[str]]:
    """Return (selected test names, report lines)."""
    all_names = sorted({name for _, name in pairs})
    full_reason = _full_suite_reason(paths, root)
    if full_reason:
        return all_names, [f"full suite: {full_reason}"]

    modules = changed_modules(paths)
    users = table_users(paths, root)
    deps = dependents((modules | users) - BROAD_MODULES, root)
    wanted = modules | deps | users

    # Deeper submodule tokens (e.g. affinity_loading under creators_v2) and
    # their significant parts link incident paths to integration binaries.
    deep_tokens: set[str] = set()
    for path in paths:
        deep_tokens |= _submodule_tokens(path)
    binary_segment_pool = {
        t for binary, _ in pairs
        for t in _split_tokens(binary)
        if len(t) >= 4
    }
    generic = {"loading", "handler", "service", "common", "support", "helpers",
               "tests", "utils", "default", "shared"}
    extra_binary_tokens: set[str] = set()
    for token in deep_tokens:
        extra_binary_tokens.add(token)
        for part in _split_tokens(token):
            if len(part) >= 6 and part not in generic and part in binary_segment_pool:
                extra_binary_tokens.add(part)

    # Nested test fixtures/helpers map to owning top-level test binaries.
    fixture_owners: set[str] = set()
    for path in paths:
        fixture_owners |= _fixture_owner_binaries(path, root)

    selected: set[str] = set()
    reasons: dict[str, str] = {}
    binary_patterns = {
        module: _binary_module_pattern(module) for module in (wanted | extra_binary_tokens)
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
    # Select any test whose binary is an owning fixture binary.
    if fixture_owners:
        for binary, name in pairs:
            binary_stem = Path(binary.replace("::", "/")).name
            candidates = {binary, binary_stem}
            if "::" in binary:
                candidates.add(binary.split("::")[-1])
            if candidates & fixture_owners:
                selected.add(name)
                reasons.setdefault(name, f"fixture owner binary {sorted(candidates & fixture_owners)[0]}")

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

    narrow = modules - BROAD_MODULES - {"migrate"}
    fixture_stems = {
        Path(p).stem for p in paths
        if p.startswith(TESTS) and "/" in p[len(TESTS):]
    }
    narrow_for_place = narrow - fixture_stems
    non_smoke = [n for n in selected if not reasons.get(n, "").startswith("smoke:")]
    if narrow_for_place and not non_smoke:
        return all_names, [
            "full suite: changed modules could not be placed: "
            f"{', '.join(sorted(narrow_for_place))}"]
    if fixture_stems and not non_smoke:
        return all_names, [
            "full suite: changed fixtures could not be placed: "
            f"{', '.join(sorted(fixture_stems))}"]
    report = [
        f"changed modules: {', '.join(sorted(modules)) or 'none'}",
        f"dependent modules: {', '.join(sorted(deps)) or 'none'}",
        f"users of changed tables: {', '.join(sorted(users)) or 'none'}",
    ]
    if extra_binary_tokens:
        report.append(f"extra binary tokens: {', '.join(sorted(extra_binary_tokens))}")
    if fixture_owners:
        report.append(f"fixture owner binaries: {', '.join(sorted(fixture_owners))}")
    report.append(f"selected {len(selected)} of {len(all_names)} server tests")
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

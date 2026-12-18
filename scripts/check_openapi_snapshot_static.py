#!/usr/bin/env python3
"""Static pre-push guard for frontend/src/generated/openapi.json.

Validates the committed OpenAPI snapshot without cargo/node builds. It checks
properties that the Node renderer (scripts/export_openapi_schema.mjs) owns
deterministically: JSON parse, deep key ordering, local $ref resolution, and no
unnecessary ``\\uXXXX`` unicode escapes. It does NOT attempt full semantic
parity with the Rust/cargo generator.
"""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path

DEFAULT_PATH = Path("frontend/src/generated/openapi.json")
UNICODE_ESCAPE_RE = re.compile(r"\\u[0-9a-fA-F]{4}")


def _json_pointer_get(document: object, ref: str) -> bool:
    """Return True when a local JSON Pointer ref resolves in *document*."""
    if ref == "#":
        return True
    if not ref.startswith("#/"):
        return False
    current: object = document
    for raw_part in ref[2:].split("/"):
        part = raw_part.replace("~1", "/").replace("~0", "~")
        if isinstance(current, list):
            if not part.isdigit():
                return False
            index = int(part)
            if index < 0 or index >= len(current):
                return False
            current = current[index]
        elif isinstance(current, dict):
            if part not in current:
                return False
            current = current[part]
        else:
            return False
    return True


def _duplicate_key_pairs_hook(pairs: list[tuple[str, object]]) -> dict[str, object]:
    """Build a dict while rejecting duplicate keys."""
    obj: dict[str, object] = {}
    for key, value in pairs:
        if key in obj:
            # Mark duplicates with a sentinel key so the caller can report them.
            # Keep first value stable; checker reports the duplicate separately.
            dup_key = f"__DUPLICATE__{key}__{len(obj)}"
            obj[dup_key] = value
            continue
        obj[key] = value
    return obj


def parse_json_with_duplicate_keys(text: str) -> tuple[object, list[str]]:
    """Parse JSON and report duplicate object keys.

    Returns the parsed value (last duplicate wins are NOT used; duplicates are
    captured as sentinel entries) and a list of duplicate-key messages.
    """
    duplicates: list[str] = []

    def hook(pairs: list[tuple[str, object]]) -> dict[str, object]:
        obj: dict[str, object] = {}
        seen: set[str] = set()
        for key, value in pairs:
            if key in seen:
                duplicates.append(key)
                # preserve deterministic structure by keeping the latest value
                obj[key] = value
                continue
            seen.add(key)
            obj[key] = value
        return obj

    value = json.loads(text, object_pairs_hook=hook)
    return value, duplicates


def check_key_order(value: object, path: str = "$") -> list[str]:
    """Return errors for object keys not sorted alphabetically (deep)."""
    errors: list[str] = []
    if isinstance(value, dict):
        keys = list(value.keys())
        sorted_keys = sorted(keys)
        if keys != sorted_keys:
            # Show a small actionable diff.
            first_bad = next(
                (
                    i
                    for i, (a, b) in enumerate(zip(keys, sorted_keys, strict=True))
                    if a != b
                ),
                len(sorted_keys),
            )
            errors.append(
                f"{path}: object keys are not sorted alphabetically "
                f"(first mismatch at index {first_bad}: saw {keys[first_bad]!r}, expected {sorted_keys[first_bad]!r}; "
                f"keys={keys[:8]}{'...' if len(keys) > 8 else ''})"
            )
        for key, child in value.items():
            errors.extend(check_key_order(child, f"{path}.{key}"))
    elif isinstance(value, list):
        for index, child in enumerate(value):
            errors.extend(check_key_order(child, f"{path}[{index}]"))
    return errors


def check_local_refs(value: object, document: object, path: str = "$") -> list[str]:
    """Return errors for dangling local $ref pointers."""
    errors: list[str] = []
    if isinstance(value, dict):
        ref = value.get("$ref")
        if isinstance(ref, str) and ref.startswith("#"):
            if not _json_pointer_get(document, ref):
                errors.append(f"{path}.$ref: dangling local ref {ref!r}")
        for key, child in value.items():
            errors.extend(check_local_refs(child, document, f"{path}.{key}"))
    elif isinstance(value, list):
        for index, child in enumerate(value):
            errors.extend(check_local_refs(child, document, f"{path}[{index}]"))
    return errors


def check_required_properties(value: object, path: str = "$") -> list[str]:
    """Return errors for obviously invalid required/property mismatches.

    Conservative: only reports when an object defines both ``properties`` (dict)
    and ``required`` (list) and has no composition keywords at the same level.
    """
    errors: list[str] = []
    if isinstance(value, dict):
        required = value.get("required")
        properties = value.get("properties")
        if (
            isinstance(required, list)
            and isinstance(properties, dict)
            and not any(k in value for k in ("allOf", "oneOf", "anyOf"))
        ):
            missing = [name for name in required if isinstance(name, str) and name not in properties]
            if missing:
                errors.append(
                    f"{path}: required fields missing from properties: {missing[:10]}"
                )
        for key, child in value.items():
            errors.extend(check_required_properties(child, f"{path}.{key}"))
    elif isinstance(value, list):
        for index, child in enumerate(value):
            errors.extend(check_required_properties(child, f"{path}[{index}]"))
    return errors


def check_unicode_escapes(text: str) -> list[str]:
    """Return errors for unnecessary/unexpected \\uXXXX escape sequences.

    The Node renderer uses JSON.stringify with literal unicode output
    (ensure_ascii=False equivalent), so printable unicode characters should not be
    escaped as ``\\uXXXX``. JSON.stringify only emits ``\\uXXXX`` for control
    characters; control chars are not expected in this snapshot. Any ``\\uXXXX``
    sequence is therefore reported as unexpected.
    """
    errors: list[str] = []
    for match in UNICODE_ESCAPE_RE.finditer(text):
        # Ignore escaped-backslash followed by uXXXX? A real JSON unicode escape
        # is backslash + u + 4 hex digits. In raw JSON text that is always a
        # single backslash before u (an odd number of preceding backslashes).
        start = match.start()
        slashes = 0
        i = start - 1
        while i >= 0 and text[i] == "\\":
            slashes += 1
            i -= 1
        if slashes % 2 == 1:
            # The backslash before 'u' is itself escaped by a preceding backslash,
            # so this is not a JSON unicode escape sequence.
            continue
        line = text.count("\n", 0, start) + 1
        col = start - (text.rfind("\n", 0, start) + 1) + 1
        snippet = text[start : start + 20]
        errors.append(
            f"line {line}, col {col}: unexpected unicode escape {snippet!r}; "
            "renderer emits literal unicode (JSON.stringify), so \\uXXXX escapes indicate hand-edit drift"
        )
        if len(errors) >= 20:
            errors.append("... additional unicode escape errors omitted")
            break
    return errors


def check_openapi_snapshot(path: Path) -> list[str]:
    """Run all static checks and return a list of actionable errors."""
    errors: list[str] = []
    try:
        text = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        return [f"{path}: file not found"]
    except OSError as exc:
        return [f"{path}: cannot read file: {exc}"]

    errors.extend(check_unicode_escapes(text))

    try:
        document, duplicates = parse_json_with_duplicate_keys(text)
    except json.JSONDecodeError as exc:
        return [*errors, f"{path}: invalid JSON: {exc.msg} at line {exc.lineno} col {exc.colno}"]

    for key in duplicates:
        errors.append(f"$: duplicate object key {key!r} detected (JSON would keep last value silently)")

    if not isinstance(document, dict):
        errors.append(f"$: top-level OpenAPI document must be a JSON object, got {type(document).__name__}")
        return errors

    errors.extend(check_key_order(document))
    errors.extend(check_local_refs(document, document))
    errors.extend(check_required_properties(document))
    return errors


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    """Parse CLI arguments."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "path",
        nargs="?",
        default=str(DEFAULT_PATH),
        help=f"Path to OpenAPI snapshot JSON (default: {DEFAULT_PATH})",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    """CLI entrypoint."""
    args = parse_args(argv)
    path = Path(args.path)
    errors = check_openapi_snapshot(path)
    if errors:
        print(f"OpenAPI snapshot static check failed: {path}")
        for error in errors:
            print(f" - {error}")
        print(
            "Hint: regenerate with `pnpm run generate:api-contract` when schema changes are intentional; "
            "do not hand-edit frontend/src/generated/openapi.json."
        )
        return 1
    print(f"OpenAPI snapshot static check passed: {path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

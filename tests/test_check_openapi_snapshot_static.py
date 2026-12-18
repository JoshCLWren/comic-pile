"""Tests for the static OpenAPI snapshot guard (no cargo/node builds)."""

from __future__ import annotations

import importlib.util
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT_PATH = ROOT / "scripts" / "check_openapi_snapshot_static.py"
SPEC = importlib.util.spec_from_file_location("check_openapi_snapshot_static", SCRIPT_PATH)
assert SPEC and SPEC.loader
guard = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = guard
SPEC.loader.exec_module(guard)


def run_guard(*args: str) -> tuple[int, str, str]:
    """Run the CLI and capture exit code/stdout/stderr."""
    stdout = io.StringIO()
    stderr = io.StringIO()
    with redirect_stdout(stdout), redirect_stderr(stderr):
        result = guard.main(list(args))
    return result, stdout.getvalue(), stderr.getvalue()


class CheckOpenapiSnapshotStaticTests(unittest.TestCase):
    """Exercise the lightweight static snapshot checks."""

    def temp_path(self, content: str) -> Path:
        """Write *content* to a temp JSON file and return its path."""
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        path = Path(td.name) / "openapi.json"
        path.write_text(content, encoding="utf-8")
        return path

    def test_pass_fixture(self) -> None:
        """A sorted, ref-valid snapshot passes."""
        doc = {
            "components": {
                "schemas": {
                    "Book": {
                        "properties": {
                            "id": {"type": "integer"},
                            "name": {"type": "string"},
                        },
                        "required": ["id", "name"],
                        "type": "object",
                    }
                }
            },
            "info": {"title": "ComicPile", "version": "1.0.0"},
            "openapi": "3.1.0",
            "paths": {
                "/api/v1/books": {
                    "get": {
                        "responses": {
                            "200": {
                                "content": {
                                    "application/json": {
                                        "schema": {"$ref": "#/components/schemas/Book"}
                                    }
                                },
                                "description": "ok",
                            }
                        }
                    }
                }
            },
        }
        path = self.temp_path(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")
        code, out, err = run_guard(str(path))
        self.assertEqual(code, 0, out + err)
        self.assertIn("passed", out)

    def test_unsorted_nested_keys(self) -> None:
        """Nested object keys out of alphabetical order fail with path context."""
        # Top-level keys intentionally out of order ("openapi" before "info").
        content = """{
  "openapi": "3.1.0",
  "info": {
    "version": "1.0.0",
    "title": "ComicPile"
  },
  "paths": {}
}
"""
        path = self.temp_path(content)
        code, out, _ = run_guard(str(path))
        self.assertEqual(code, 1)
        self.assertIn("not sorted alphabetically", out)
        # Reports the first bad location (top-level or nested).
        self.assertTrue("$.info" in out or "$:" in out, out)

    def test_dangling_local_ref(self) -> None:
        """A local $ref that does not resolve fails."""
        doc = {
            "components": {"schemas": {"Book": {"type": "object"}}},
            "openapi": "3.1.0",
            "paths": {
                "/api/v1/books": {
                    "get": {
                        "responses": {
                            "200": {
                                "content": {
                                    "application/json": {
                                        "schema": {"$ref": "#/components/schemas/Missing"}
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
        path = self.temp_path(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")
        code, out, _ = run_guard(str(path))
        self.assertEqual(code, 1)
        self.assertIn("dangling local ref", out)
        self.assertIn("#/components/schemas/Missing", out)

    def test_unnecessary_unicode_escape_fails(self) -> None:
        """Escaped printable unicode fails; renderer emits literal unicode."""
        # JSON is valid but contains an unnecessary \u00e9 escape (renderer would emit literal é).
        content = (
            '{\n'
            '  "info": {"title": "caf\\u00e9"},\n'
            '  "openapi": "3.1.0",\n'
            '  "paths": {}\n'
            '}\n'
        )
        path = self.temp_path(content)
        code, out, _ = run_guard(str(path))
        self.assertEqual(code, 1)
        self.assertIn("unexpected unicode escape", out)

    def test_literal_unicode_passes_escape_rule(self) -> None:
        """Literal non-ASCII characters pass (matches renderer JSON.stringify output)."""
        content = (
            '{\n'
            '  "info": {"title": "caf\u00e9 \u2014 arrow \u2192"},\n'
            '  "openapi": "3.1.0",\n'
            '  "paths": {}\n'
            '}\n'
        )
        path = self.temp_path(content)
        code, out, err = run_guard(str(path))
        self.assertEqual(code, 0, out + err)

    def test_malformed_json(self) -> None:
        """Malformed JSON reports a parse error."""
        path = self.temp_path('{"openapi": "3.1.0",\n')
        code, out, _ = run_guard(str(path))
        self.assertEqual(code, 1)
        self.assertIn("invalid JSON", out)

    def test_duplicate_key_detected(self) -> None:
        """Duplicate keys are reported (JSON parsers would silently keep last)."""
        content = '{\n  "openapi": "3.1.0",\n  "openapi": "3.1.0",\n  "paths": {}\n}\n'
        path = self.temp_path(content)
        code, out, _ = run_guard(str(path))
        self.assertEqual(code, 1)
        self.assertIn("duplicate object key", out)

    def test_required_missing_from_properties(self) -> None:
        """Obvious required/property mismatch is reported (conservative case)."""
        doc = {
            "components": {
                "schemas": {
                    "Book": {
                        "properties": {"id": {"type": "integer"}},
                        "required": ["id", "name"],
                        "type": "object",
                    }
                }
            },
            "info": {"title": "ComicPile", "version": "1.0.0"},
            "openapi": "3.1.0",
            "paths": {},
        }
        path = self.temp_path(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")
        code, out, _ = run_guard(str(path))
        self.assertEqual(code, 1)
        self.assertIn("required fields missing from properties", out)
        self.assertIn("name", out)

    def test_default_path_argument(self) -> None:
        """CLI accepts an explicit path argument (default is repo snapshot path)."""
        # Use the real schema as a smoke test only if present; otherwise skip.
        real = ROOT / "frontend" / "src" / "generated" / "openapi.json"
        if not real.exists():
            self.skipTest("real snapshot not present in this worktree")
        code, out, err = run_guard(str(real))
        self.assertEqual(code, 0, out + err)


if __name__ == "__main__":
    unittest.main()

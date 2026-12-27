"""Server test picker (#8022 part 2): just enough, doubt runs everything."""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rust_test_picker import changed_modules, pick

PAIRS = [
    ("roll-service", "activity::tests::filters"),
    ("roll-service", "activity::tests::auth_required"),
    ("roll-service", "queue::tests::order"),
    ("roll-service", "dice::tests::ladder"),
    ("activity_http", "activity_list_returns_rows"),
    ("auth_http", "login_sign_in_works"),
    ("roll_http", "fresh_roll_picks_one"),
    ("roll_http", "roll_again_replaces"),
    ("rating_http", "rating_steps_die"),
    ("queue_http", "queue_lists_threads"),
] + [("roll-service", f"other{i}::tests::case") for i in range(30)]


def _root(tmp: str, files: dict[str, str]) -> Path:
    root = Path(tmp)
    for rel, text in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    return root


class PickerTests(unittest.TestCase):
    """Picker selection and fail-closed cases."""
    def test_one_module_picks_its_tests_dependents_and_smoke(self) -> None:
        """One module picks its tests, dependents and smoke, under a third."""
        with tempfile.TemporaryDirectory() as tmp:
            root = _root(tmp, {
                "native/roll-service/src/activity.rs": "pub fn x() {}",
                "native/roll-service/src/queue.rs":
                    "use crate::activity::x;",
                "native/roll-service/src/dice.rs": "pub fn y() {}",
            })
            selected, report = pick(
                ["native/roll-service/src/activity.rs",
                 ".file-size-baseline/native.json"],
                PAIRS, root)
        self.assertIn("activity::tests::filters", selected)
        self.assertIn("activity_list_returns_rows", selected)
        self.assertIn("queue::tests::order", selected)  # dependent
        self.assertIn("login_sign_in_works", selected)  # smoke
        self.assertIn("rating_steps_die", selected)  # smoke
        self.assertNotIn("dice::tests::ladder", selected)
        self.assertLess(len(selected), len({n for _, n in PAIRS}) / 3)
        self.assertTrue(any("selected" in line for line in report))

    def test_grouped_crate_import_picks_dependent_module(self) -> None:
        """Grouped and nested crate imports select the dependent's tests."""
        with tempfile.TemporaryDirectory() as tmp:
            root = _root(tmp, {
                "native/roll-service/src/activity.rs": "pub fn x() {}",
                "native/roll-service/src/dice.rs": (
                    "use crate :: {config::Setting, /* note; */ "
                    "activity::{x, nested::y}};"
                ),
                "native/roll-service/src/other0.rs": (
                    "use crate::{activity_feed::latest};"
                ),
            })
            selected, report = pick(
                ["native/roll-service/src/activity.rs"], PAIRS, root,
            )
        self.assertIn("dice::tests::ladder", selected)
        self.assertNotIn("other0::tests::case", selected)
        self.assertIn("dependent modules: dice", report)

    def test_comment_separated_crate_paths_pick_dependents(self) -> None:
        """Comments before or after the path separator must not hide a dependency."""
        imports = (
            "use crate /* note */ :: { activity::x };",
            "use crate:: /* note */ {activity::x};",
            "use crate /* note */ :: activity::x;",
            "use crate:: /* note */ activity::x;",
            "use crate // note;\n :: {activity::x};",
            "use crate:: /* outer /* nested; */ tail */ activity::x;",
        )
        for source in imports:
            with self.subTest(source=source), tempfile.TemporaryDirectory() as tmp:
                root = _root(tmp, {
                    "native/roll-service/src/activity.rs": "pub fn x() {}",
                    "native/roll-service/src/dice.rs": source,
                    "native/roll-service/src/other0.rs": (
                        "use crate /* note */ :: {activity_feed::latest};"
                    ),
                })
                selected, report = pick(
                    ["native/roll-service/src/activity.rs"], PAIRS, root,
                )
                self.assertIn("dice::tests::ladder", selected)
                self.assertNotIn("other0::tests::case", selected)
                self.assertIn("dependent modules: dice", report)

    def test_compound_binary_matches_the_complete_module_name(self) -> None:
        """An integration-only compound module is covered without a full run."""
        pairs = PAIRS + [
            ("comicpile-roll-service::queue_exclusions_http", "snoozed_is_hidden"),
            ("comicpile-roll-service::dequeue_exclusions_http", "unrelated_first"),
            ("comicpile-roll-service::queue_exclusions2_http", "unrelated_second"),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            root = _root(tmp, {
                "native/roll-service/src/queue_exclusions.rs": "pub fn x() {}",
            })
            selected, report = pick(
                ["native/roll-service/src/queue_exclusions.rs"], pairs, root,
            )
        self.assertIn("snoozed_is_hidden", selected)
        self.assertNotIn("unrelated_first", selected)
        self.assertNotIn("unrelated_second", selected)
        self.assertIn("  snoozed_is_hidden (integration binary for queue_exclusions)", report)

    def test_broad_and_unknown_run_full(self) -> None:
        """Broad, shared and unknown paths run everything."""
        all_names = sorted({n for _, n in PAIRS})
        for path in (
            "native/roll-service/src/db.rs",
            "native/roll-service/src/db/pool.rs",
            "native/roll-service/src/auth/session.rs",
            "native/roll-service/src/lib.rs",
            "native/migrate/migrations/U1__x.sql",
            "native/roll-service/tests/support.rs",
            "Cargo.lock",
            ".github/workflows/rust-roll.yml",
            "scripts/rust_test_picker.py",
            "native/roll-service/Cargo.toml",
        ):
            with self.subTest(path=path), tempfile.TemporaryDirectory() as tmp:
                selected, _ = pick([path], PAIRS, Path(tmp))
                self.assertEqual(selected, all_names)

    def test_module_without_tests_runs_full(self) -> None:
        """A module with no discovered tests runs everything."""
        with tempfile.TemporaryDirectory() as tmp:
            selected, report = pick(
                ["native/roll-service/src/nonexistent_module.rs"],
                PAIRS, Path(tmp))
        self.assertEqual(len(selected), len({n for _, n in PAIRS}))
        self.assertIn("no tests discovered", report[0])

    def test_missing_smoke_category_runs_full(self) -> None:
        """A missing smoke category runs everything."""
        pairs = [p for p in PAIRS if "login" not in p[1]
                 and "sign_in" not in p[1]]
        with tempfile.TemporaryDirectory() as tmp:
            root = _root(tmp, {
                "native/roll-service/src/activity.rs": "pub fn x() {}",
            })
            selected, report = pick(
                ["native/roll-service/src/activity.rs"], pairs, root)
        self.assertIn("smoke category sign in", report[0])
        self.assertEqual(len(selected), len({n for _, n in pairs}))

    def test_changed_modules_ignores_non_server_areas(self) -> None:
        """Non-server areas add no modules."""
        self.assertEqual(
            changed_modules(["frontend/src/App.tsx", "docs/x.md",
                             "native/roll-service/src/activity.rs"]),
            frozenset({"activity"}))
        self.assertIsNone(changed_modules(["frontend/src/App.tsx"]))
        self.assertIsNone(changed_modules([]))


if __name__ == "__main__":
    unittest.main()

"""Server test picker (#8022 part 2): a pull request runs what it touches."""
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
    """Picker selection cases."""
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

    def test_broad_and_unknown_server_impact_runs_full_suite(self) -> None:
        """Foundations, test support and unknown server impact run full."""
        pairs = PAIRS + [
            ("roll-service", "db::tests::pool"),
            ("comicpile-migrate", "applies_in_order"),
            ("roll-service", "test_support::tests::helper"),
        ]
        for path in (
            "native/roll-service/src/db/pool.rs",
            "native/roll-service/src/test_support.rs",
            "native/roll-service/Cargo.toml",
        ):
            with self.subTest(path=path), tempfile.TemporaryDirectory() as tmp:
                selected, report = pick([path], pairs, Path(tmp))
                self.assertEqual(set(selected), {n for _, n in pairs})
                self.assertTrue(report[0].startswith("full suite:"), report)

    def test_non_server_tooling_stays_small(self) -> None:
        """Non-server tooling paths do not pull in the server suite."""
        pairs = PAIRS + [
            ("roll-service", "db::tests::pool"),
            ("comicpile-migrate", "applies_in_order"),
        ]
        smoke, _ = pick([], pairs, Path("."))
        with tempfile.TemporaryDirectory() as tmp:
            selected, _ = pick([".github/workflows/rust-roll.yml"], pairs, Path(tmp))
        self.assertEqual(set(selected), set(smoke))
        self.assertLess(len(selected), len(pairs) / 3)

    def test_a_migration_picks_the_users_of_its_tables(self) -> None:
        """Code and integration tests that query a changed table run."""
        pairs = PAIRS + [
            ("roll-service", "snoozer::tests::case"),
            ("roll-service::purge_http", "removes_rows"),
            ("roll-service", "bystander::tests::case"),
            ("roll-service", "caller::tests::case"),
        ]
        migration = "native/migrate/migrations/U1__snooze.sql"
        with tempfile.TemporaryDirectory() as tmp:
            root = _root(tmp, {
                migration: "ALTER TABLE public.thread_snoozes ADD COLUMN x int;",
                "native/roll-service/src/snoozer.rs":
                    'const Q: &str = "SELECT 1 FROM thread_snoozes";',
                "native/roll-service/src/bystander.rs":
                    'const Q: &str = "SELECT 1 FROM users";',
                "native/roll-service/src/caller.rs": "use crate::snoozer::x;",
                "native/roll-service/tests/purge_http.rs":
                    'const Q: &str = "INSERT INTO thread_snoozes DEFAULT VALUES";',
            })
            selected, _ = pick([migration], pairs, root)
        self.assertIn("snoozer::tests::case", selected)
        self.assertIn("removes_rows", selected)
        self.assertIn("caller::tests::case", selected)
        self.assertNotIn("bystander::tests::case", selected)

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

    def test_affinity_loading_incident_selects_issue_affinity_http(self) -> None:
        """#8022 incident: affinity submodule change must select issue_affinity_http."""
        pairs = PAIRS + [
            ("roll-service", "creators_v2::affinity_loading::tests::scoped"),
            ("comicpile-roll-service::issue_affinity_http", "rated_target_returns_scores"),
            ("comicpile-roll-service::issue_affinity_http", "unowned_target_404"),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            root = _root(tmp, {
                "native/roll-service/src/creators_v2/affinity_loading/scoped.rs":
                    "pub fn x() {}",
            })
            selected, report = pick(
                ["native/roll-service/src/creators_v2/affinity_loading/scoped.rs"],
                pairs, root,
            )
        self.assertIn("rated_target_returns_scores", selected)
        self.assertIn("unowned_target_404", selected)
        self.assertIn("creators_v2::affinity_loading::tests::scoped", selected)
        self.assertNotIn("dice::tests::ladder", selected)
        self.assertTrue(any("issue_affinity_http" in line or "affinity" in line
                            for line in report))

    def test_affinity_fixture_change_selects_issue_affinity_http(self) -> None:
        """#8022 incident: affinity fixture change must select owning HTTP binary."""
        pairs = PAIRS + [
            ("comicpile-roll-service::issue_affinity_http", "rated_target_returns_scores"),
            ("comicpile-roll-service::affinity_full_fixture", "fixture_smoke"),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            root = _root(tmp, {
                "native/roll-service/tests/issue_affinity_http.rs":
                    '#[path = "fixtures/affinity/wolverine_65.rs"] mod wolverine_65;',
                "native/roll-service/tests/affinity_full_fixture.rs":
                    '#[path = "fixtures/affinity/wolverine_65.rs"] mod wolverine_65;',
                "native/roll-service/tests/fixtures/affinity/wolverine_65.rs":
                    "pub fn fixture() {}",
            })
            selected, report = pick(
                ["native/roll-service/tests/fixtures/affinity/wolverine_65.rs"],
                pairs, root,
            )
        self.assertIn("rated_target_returns_scores", selected)
        self.assertIn("fixture_smoke", selected)
        self.assertNotIn("dice::tests::ladder", selected)
        self.assertTrue(any("fixture owner binary" in line for line in report))

    def test_changed_modules_ignores_non_server_areas(self) -> None:
        """Non-server areas add no modules."""
        self.assertEqual(
            changed_modules(["frontend/src/App.tsx", "docs/x.md",
                             "native/roll-service/src/activity.rs"]),
            frozenset({"activity"}))
        self.assertEqual(changed_modules(["frontend/src/App.tsx"]), frozenset())


if __name__ == "__main__":
    unittest.main()

//! #8385: the set-based detail loader returns exactly what the whole-library
//! fold returned, over generated libraries that mix every rule the fold applies:
//! provider and manual credits, roles, duplicate copies, catalog links, merged
//! issues, undone and repeated ratings, and a second reader.

use super::super::detail_load::load_detail;
use super::super::detail_reference::build_detail;
use super::super::page_cursor::DetailCursor;
use super::super::*;
use crate::test_support::{reset_for_test, test_state};
use serde_json::{json, Value};

/// A fixed linear congruential sequence, so a failing seed replays.
struct Sequence(u64);

impl Sequence {
    fn next(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % bound
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next(100) < percent
    }

    fn pick<'a>(&mut self, values: &[&'a str]) -> &'a str {
        values[self.next(values.len() as u64) as usize]
    }
}

const TITLES: &[&str] = &[
    "alpha", "Alpha", "ALPHA", "beta", "Éclair", "éclair", "Zeta", "Same", "Same", "same 2",
    "X-Men", "x men",
];
const PROVIDER_ROLES: &[&str] = &[
    "writer",
    "Penciller",
    "cover",
    "colorist",
    "editor",
    "",
    "writer, inker",
    "artist, editor",
];
const MANUAL_NAMES: &[&str] = &["Manual Person", "  Manual   Person ", "Other Hand", "Third  Hand"];
const MANUAL_ROLES: &[&str] = &["Writer", "cover artist", "penciller", "letterer", "Colour  Flats"];
const RATINGS: &[f64] = &[0.5, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0];
const OWNER: i32 = 1;
const STRANGER: i32 = 2;

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn credits(random: &mut Sequence) -> Value {
    let people = [(7_i64, "Prolific"), (8, "Second"), (9, "Third")];
    let mut out = Vec::new();
    for (id, name) in people {
        if random.chance(if id == 7 { 70 } else { 30 }) {
            out.push(json!({"id": id, "name": name, "role": random.pick(PROVIDER_ROLES)}));
        }
    }
    Value::Array(out)
}

fn fixture(seed: u64) -> String {
    let mut random = Sequence(seed);
    let mut sql = vec![format!(
        "INSERT INTO users (id, username) VALUES ({OWNER}, 'parity-reader'), ({STRANGER}, 'stranger')"
    )];
    const IDENTITIES: u64 = 40;
    for identity in 1..=IDENTITIES {
        sql.push(format!(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ({identity}, 'comicvine', 'issue', '4000-{identity}', {}, \
             NOW(), NOW())",
            quote(&json!({"creator_credits": credits(&mut random)}).to_string())
        ));
    }
    for catalog in 1..=6 {
        sql.push(format!(
            "INSERT INTO catalog_issues (id, canonical_external_identity_id, created_at, updated_at) \
             VALUES ({catalog}, {catalog}, NOW(), NOW())"
        ));
    }
    let mut issue = 0_i32;
    for thread in 1..=18_i32 {
        let user = if thread > 15 { STRANGER } else { OWNER };
        sql.push(format!(
            "INSERT INTO threads (id, title, issues_remaining, queue_position, status, user_id) \
             VALUES ({thread}, {}, 0, {}, 'active', {user})",
            quote(random.pick(TITLES)),
            random.next(6) + 1,
        ));
        if random.chance(45) {
            for position in 0..random.next(4) + 1 {
                let role = if random.chance(25) {
                    "NULL".to_string()
                } else {
                    quote(random.pick(MANUAL_ROLES))
                };
                sql.push(format!(
                    "INSERT INTO thread_manual_credits (thread_id, name, role, \"position\") \
                     VALUES ({thread}, {}, {role}, {position})",
                    quote(random.pick(MANUAL_NAMES)),
                ));
            }
        }
        let mut first_in_thread = None;
        for position in 1..=random.next(9) + 1 {
            issue += 1;
            let status = if random.chance(50) { "read" } else { "unread" };
            let catalog = if random.chance(12) {
                (random.next(6) + 1).to_string()
            } else {
                "NULL".to_string()
            };
            let merged = match first_in_thread {
                Some(canonical) if random.chance(7) => format!("{canonical}"),
                _ => "NULL".to_string(),
            };
            sql.push(format!(
                "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position, \
                 catalog_issue_id, merged_into_issue_id) VALUES ({issue}, {thread}, '{position}', \
                 '{status}', NOW(), {}, {catalog}, {merged})",
                20 - position,
            ));
            first_in_thread.get_or_insert(issue);
            if random.chance(55) {
                let first = random.next(IDENTITIES) + 1;
                let second = random.next(IDENTITIES) + 1;
                let mut mapped = vec![first];
                if random.chance(10) && second != first {
                    mapped.push(second);
                }
                for identity in mapped {
                    sql.push(format!(
                        "INSERT INTO issue_external_identity_mappings (issue_id, \
                         external_identity_id, status, created_at, updated_at) \
                         VALUES ({issue}, {identity}, 'confirmed', NOW(), NOW())"
                    ));
                }
            }
            for _ in 0..random.next(3) {
                if !random.chance(60) {
                    continue;
                }
                let undone = if random.chance(15) { "9001" } else { "NULL" };
                sql.push(format!(
                    "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id, \
                     undone_by_snapshot_id) VALUES ('rate', TIMESTAMPTZ '2026-01-01 00:00:00+00' \
                     + make_interval(days => {}, secs => 0.123456), {thread}, {issue}, {}, {user}, \
                     {undone})",
                    random.next(5),
                    RATINGS[random.next(RATINGS.len() as u64) as usize],
                ));
            }
        }
    }
    sql.join(";\n")
}

/// The response the route built before #8385.
async fn reference(
    state: &AppState,
    creator_id: i64,
    limit: usize,
    page: DetailPage,
) -> Value {
    let library = load_library(
        state,
        OWNER,
        LibraryScope::Creators(vec![creator_id]),
        false,
    )
    .await
    .expect("reference library");
    match attribution(&library, creator_id) {
        Some(owner) => serde_json::to_value(build_detail(
            &library,
            &format!("creator:{creator_id}"),
            creator_id,
            &owner,
            limit,
            page,
        ))
        .expect("reference body"),
        None => Value::Null,
    }
}

async fn bounded(state: &AppState, creator_id: i64, limit: usize, page: DetailPage) -> Value {
    let response = load_detail(
        state,
        OWNER,
        &format!("creator:{creator_id}"),
        creator_id,
        limit,
        page,
    )
    .await
    .expect("set-based detail");
    serde_json::to_value(response).expect("body")
}

fn seek(token: &str) -> DetailPage {
    if token.is_empty() {
        DetailPage::Seek(None)
    } else {
        DetailPage::Seek(Some(DetailCursor::decode(token).expect("issued cursor")))
    }
}

#[tokio::test]
async fn set_based_detail_matches_the_whole_library_fold() {
    let state = test_state(2).await.expect("test database");
    let creators = [
        7,
        8,
        9,
        manual_creator_id("Manual Person"),
        manual_creator_id("Other Hand"),
        999_999,
    ];
    let mut compared = 0;
    let mut provider_found = 0;
    let mut continued = 0;
    for seed in 1..=8_u64 {
        let _guard = reset_for_test(&state).await;
        state
            .pool
            .get()
            .await
            .expect("seed connection")
            .batch_execute(&fixture(seed))
            .await
            .expect("seed fixture");
        for creator_id in creators {
            for limit in [1, 3, 100] {
                for offset in [0, 2, 40] {
                    let expected =
                        reference(&state, creator_id, limit, DetailPage::Legacy(offset)).await;
                    let actual =
                        bounded(&state, creator_id, limit, DetailPage::Legacy(offset)).await;
                    assert_eq!(
                        actual, expected,
                        "seed {seed} creator {creator_id} limit {limit} offset {offset}"
                    );
                    compared += usize::from(!expected.is_null());
                    provider_found += usize::from(creator_id < 10 && !expected.is_null());
                }
                let mut token = String::new();
                for step in 0..200 {
                    let expected = reference(&state, creator_id, limit, seek(&token)).await;
                    let actual = bounded(&state, creator_id, limit, seek(&token)).await;
                    assert_eq!(
                        actual, expected,
                        "seed {seed} creator {creator_id} limit {limit} step {step}"
                    );
                    match expected["next_cursor"].as_str() {
                        Some(next) => token = next.to_string(),
                        None => break,
                    }
                    continued += 1;
                }
            }
        }
    }
    assert!(compared > 100, "the fixtures must credit the creators: {compared}");
    assert!(provider_found > 100, "provider credits must be seeded: {provider_found}");
    assert!(continued > 100, "the walks must span pages: {continued}");
}

//! #7528: the offer ranks special faces only when the reader turned them on.
//!
//! Each reader has ten active threads on a d20, so the die has vacancies.
//! Thread 1 is the oldest unstarted thread (the Deep Cut target). Thread 3 has
//! a complete two-issue run with one issue read (the Finish Him! target).

use super::*;
use crate::roll_faces::{FaceKind, FaceRng};

const DIE: i32 = 20;
const DRAWS: usize = 2_000;

async fn db_fixture() -> (tokio_postgres::Client, tokio::sync::MutexGuard<'static, ()>) {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .expect("disposable Postgres");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, queue_position, total_issues,
                  reading_progress, status, is_blocked, created_at)
             SELECT (u - 1) * 10 + n, u, 'Series ' || n, 3, n, 3, '0%', 'active', false,
                    timestamptz '2026-01-01 00:00:00+00' + (n || ' days')::interval
             FROM generate_series(1, 2) AS u, generate_series(1, 10) AS n;
             UPDATE threads SET total_issues = 2, publishing_run_complete = true
                 WHERE id IN (3, 13);
             INSERT INTO issues
                 (thread_id, position, status, issue_number, created_at, read_at)
             SELECT id, 0, 'read', '0', NOW(), timestamptz '2026-11-01 00:00:00+00'
             FROM threads WHERE id IN (3, 13);
             INSERT INTO issues (thread_id, position, status, issue_number, created_at)
             SELECT id, 1, 'unread', '1', NOW() FROM threads WHERE id IN (3, 13);",
        )
        .await
        .expect("seed readers and threads");
    (client, guard)
}

fn pool_of(user_id: i32) -> Vec<EligibleFrontier> {
    (1..=10)
        .map(|n| EligibleFrontier {
            thread_id: (user_id - 1) * 10 + n,
            issue_id: ((user_id - 1) * 10 + n) * 100,
            queue_position: n,
        })
        .collect()
}

async fn set_switch(client: &tokio_postgres::Client, user_id: i32, on: bool) {
    client
        .execute(
            "INSERT INTO user_preferences (user_id, special_faces_enabled, created_at, updated_at)
             VALUES ($1, $2, NOW(), NOW())
             ON CONFLICT (user_id) DO UPDATE SET special_faces_enabled = EXCLUDED.special_faces_enabled",
            &[&user_id, &on],
        )
        .await
        .expect("set switch");
}

async fn targets(client: &tokio_postgres::Client, user_id: i32) -> Targets {
    let mut phases = Phases::default();
    targets_in(client, user_id, &pool_of(user_id), DIE, &mut phases)
        .await
        .expect("targets")
}

/// A fixed linear congruential source, so the 2,000 draws repeat exactly.
struct SeededRng(u64);

impl FaceRng for SeededRng {
    fn pick(&mut self, upper: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % upper as u64) as usize
    }
}

fn is_special(kind: &FaceKind) -> bool {
    matches!(kind, FaceKind::DeepCut(_) | FaceKind::FinishHim(_))
}

/// Count the seeded draws that resolve on a special face.
fn special_resolutions(user_id: i32, targets: Targets) -> usize {
    let plan = roll_faces::plan::plan_pool(&pool_of(user_id), DIE, targets.0, targets.1);
    let mut rng = SeededRng(7528);
    (0..DRAWS)
        .filter(|_| {
            let drawn = roll_faces::draw(&plan, &mut rng).expect("a comic resolves");
            is_special(&plan.faces[drawn.resolving_face - 1].kind)
        })
        .count()
}

#[tokio::test]
async fn a_default_reader_gets_no_special_faces_in_2000_seeded_draws() {
    let (client, _db) = db_fixture().await;
    let off = targets(&client, 1).await;
    assert_eq!(off, (None, None), "plan_pool receives None, None");
    let plan = roll_faces::plan::plan_pool(&pool_of(1), DIE, off.0.clone(), off.1.clone());
    assert!(
        !plan.faces.iter().any(|face| is_special(&face.kind)),
        "the plan holds comic and Roll Again faces only"
    );
    assert_eq!(special_resolutions(1, off), 0);
}

#[tokio::test]
async fn an_enabled_reader_ranks_both_faces_exactly_as_before() {
    let (client, _db) = db_fixture().await;
    set_switch(&client, 1, true).await;
    let on = targets(&client, 1).await;
    // Today's behavior: the same targets the ranking modules return directly.
    let pool = pool_of(1);
    let deep_cut = roll_faces::deep_cut::resolve_in(&client, 1, &pool, DIE)
        .await
        .expect("deep cut");
    let finish_him =
        roll_faces::finish_him::resolve_in(&client, 1, &pool, DIE, deep_cut.is_some())
            .await
            .expect("finish him");
    assert_eq!(on, (deep_cut, finish_him));
    assert_eq!(on.0.as_ref().map(|t| t.comic.thread_id), Some(1));
    assert_eq!(on.1.as_ref().map(|t| t.comic.thread_id), Some(3));
    assert!(
        special_resolutions(1, on) > 0,
        "the same 2,000 seeded draws reach a special face when it is on"
    );
}

#[tokio::test]
async fn turning_the_switch_off_again_removes_both_targets() {
    let (client, _db) = db_fixture().await;
    set_switch(&client, 1, true).await;
    assert!(targets(&client, 1).await.0.is_some());
    set_switch(&client, 1, false).await;
    assert_eq!(targets(&client, 1).await, (None, None));
}

#[tokio::test]
async fn one_readers_switch_does_not_change_another_reader() {
    let (client, _db) = db_fixture().await;
    set_switch(&client, 1, true).await;
    assert!(targets(&client, 1).await.0.is_some());
    assert_eq!(targets(&client, 2).await, (None, None));
    set_switch(&client, 2, true).await;
    set_switch(&client, 1, false).await;
    assert_eq!(targets(&client, 1).await, (None, None));
    assert_eq!(
        targets(&client, 2).await.0.map(|t| t.comic.thread_id),
        Some(11)
    );
}

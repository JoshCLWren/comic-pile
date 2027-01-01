//! #8358 (ADR R8/R9, part of #7614): ordinary reader actions stay within
//! the 100,000 database-wire-byte budget on the shared deterministic
//! 1,000-series fixture, and unrelated library growth does not increase
//! the bytes an existing-series action reads.
//!
//! Measurements are actual wire bytes from the per-request counter
//! (#8090), driven through the real router on a pool that counts plain
//! disposable-test-database connections too
//! (`test_support::db_transfer::counting_app_state`); the TLS-only
//! production counter would log zero here, and zero must never pass.
//! Creator-route budgets belong to #8355/#8356/#8357 and their owners'
//! PRs; this file covers the already-optimized Roll paths (die pool,
//! eligible ids, offer and its follow-up refetches) only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use comicpile_roll_service::{db, test_support};
use serde_json::json;
use snapshot_loads::{Library, SERIES};

const DIE_STATE: &str = "/api/v2/roll/die-state";
const ELIGIBLE: &str = "/api/v2/roll/eligible-issue-ids";
const OFFER: &str = "/api/v2/roll/offer";

/// Sanity: the counter detects a known oversized read, repeats warm
/// measurements exactly, and the budget helper refuses zero/oversized
/// results instead of letting them pass.
#[tokio::test]
async fn wire_counter_detects_oversized_reads_and_repeats_warm_reads() {
    let library = Library::start_counted().await;
    let state = library.state().clone();

    async fn read_repeated(state: &comicpile_roll_service::AppState, chars: i32) -> u64 {
        let ((), bytes) = test_support::db_transfer::measure_wire(async {
            let connection = db::checkout(state).await.expect("probe connection");
            let row = connection
                .query_one("SELECT repeat('x', $1)", &[&chars])
                .await
                .expect("repeated-characters read");
            assert_eq!(row.get::<_, String>(0).len(), chars as usize);
        })
        .await;
        bytes
    }

    // Cold: the first read on a fresh pool (new connection and statement
    // path). Checkout credits the connection after it opens, so cold
    // handshake/startup bytes are excluded from the request total; the
    // cold number is reported here and asserted real, while the warm
    // repeats carry the budget.
    let cold = read_repeated(&state, 20_000).await;
    let warm = read_repeated(&state, 20_000).await;
    let warm_again = read_repeated(&state, 20_000).await;
    eprintln!("#8358 sanity repeat('x',20000): cold={cold} warm={warm} warm_again={warm_again}");
    assert!(cold >= 20_000, "cold read must be measured: {cold}");
    assert!(
        (20_000..21_000).contains(&warm),
        "the 20,000-byte result is counted with little overhead: {warm}"
    );
    assert_eq!(warm, warm_again, "warm measurements repeat exactly");

    // Detection: an intentionally oversized result is measured large and
    // the budget helper rejects it, rejects zero, and accepts in-budget.
    let oversized = read_repeated(&state, 150_000).await;
    eprintln!("#8358 sanity repeat('x',150000): {oversized}");
    assert!(
        test_support::db_transfer::wire_exceeds_budget(oversized),
        "150,000-byte read must exceed the budget: {oversized}"
    );
    assert!(test_support::db_transfer::wire_is_unmeasured(0));
    assert!(
        std::panic::catch_unwind(|| {
            test_support::db_transfer::assert_wire_budget("oversized probe", oversized)
        })
        .is_err(),
        "an over-budget measurement must fail the budget helper"
    );
    assert!(
        std::panic::catch_unwind(|| test_support::db_transfer::assert_wire_budget("zero", 0))
            .is_err(),
        "a zero (unmeasured) result must fail the budget helper"
    );
    test_support::db_transfer::assert_wire_budget("warm probe", warm);
}

/// R8: die-state, eligible ids, one roll offer, and the die-state /
/// eligible refetches a client performs after the offer each stay
/// within 100,000 database wire bytes on the 1,000-series fixture.
#[tokio::test]
async fn roll_actions_stay_within_the_wire_budget_on_the_1000_series_fixture() {
    let library = Library::start_counted().await;
    // Loose list: the heavier offer case, exactly as #7814 exercises it.
    // Through db::checkout so the connection is credited like every
    // handler checkout (a raw pool.get() creation is never credited).
    let connection = db::checkout(library.state()).await.unwrap();
    connection
        .execute(
            "UPDATE custom_cbl_lists SET mode = 'loose' WHERE user_id = $1",
            &[&library.user_id()],
        )
        .await
        .unwrap();
    drop(connection);

    // Warm the pool so cold connection/statement effects stay out of the
    // per-action budget (they are reported by the sanity test above).
    let warmup = library.get(DIE_STATE).await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);

    let die = library.get(DIE_STATE).await;
    assert_eq!(die.status, StatusCode::OK, "{:?}", die.body);
    die.assert_wire_budget("GET roll die-state");

    let eligible = library.get(ELIGIBLE).await;
    assert_eq!(eligible.status, StatusCode::OK, "{:?}", eligible.body);
    eligible.assert_wire_budget("GET roll eligible-issue-ids");

    let offer = library
        .send(
            library.request(
                "POST",
                OFFER,
                Some(&json!({ "idempotency_key": "8358-roll-offer-001" })),
            ),
        )
        .await;
    assert_eq!(offer.status, StatusCode::OK, "{}", offer.body);
    offer.snapshot.assert_read_once();
    offer.assert_wire_budget("POST roll offer");

    // The complete user action includes the refetches the client makes
    // after a roll (die state + eligible pool), not only the isolated
    // offer call.
    let die_after = library.get(DIE_STATE).await;
    assert_eq!(die_after.status, StatusCode::OK, "{:?}", die_after.body);
    die_after.assert_wire_budget("GET roll die-state after offer");
    let eligible_after = library.get(ELIGIBLE).await;
    assert_eq!(
        eligible_after.status,
        StatusCode::OK,
        "{:?}",
        eligible_after.body
    );
    eligible_after.assert_wire_budget("GET roll eligible-issue-ids after offer");

    eprintln!(
        "#8358 R8 fixture={SERIES} series: die={}B eligible={}B(el {}B/{}q) \
         offer={}B(snapshot {}B/{}q) die_after={}B eligible_after={}B",
        die.wire_bytes,
        eligible.wire_bytes,
        eligible.snapshot.bytes,
        eligible.snapshot.loads,
        offer.wire_bytes,
        offer.snapshot.bytes,
        offer.snapshot.loads,
        die_after.wire_bytes,
        eligible_after.wire_bytes,
    );
}

/// R9: growing the reader's library from 1,000 to 10,000 series must not
/// increase the database wire bytes of a die-state read bound to the
/// reader's existing die and last roll.
#[tokio::test]
async fn unrelated_growth_does_not_increase_die_state_wire_bytes() {
    let library = Library::start_counted().await;
    let warmup = library.get(DIE_STATE).await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);

    let before = library.get(DIE_STATE).await;
    assert_eq!(before.status, StatusCode::OK, "{:?}", before.body);
    before.assert_wire_budget("die-state before growth");
    let before_again = library.get(DIE_STATE).await;
    assert_eq!(
        before_again.wire_bytes, before.wire_bytes,
        "warm die-state measurements repeat exactly"
    );

    library.grow_unrelated_series(SERIES + 1, 9_000).await;
    let conn = db::checkout(library.state()).await.unwrap();
    let grown_series: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&library.user_id()],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);
    assert_eq!(grown_series, 10_000, "the grown fixture has 10,000 series");

    // Warm again after growth, then measure the same read.
    let warmup = library.get(DIE_STATE).await;
    assert_eq!(warmup.status, StatusCode::OK, "{:?}", warmup.body);
    let after = library.get(DIE_STATE).await;
    assert_eq!(after.status, StatusCode::OK, "{:?}", after.body);
    after.assert_wire_budget("die-state after growth");
    eprintln!(
        "#8358 R9 die-state wire bytes: {SERIES} series={}B, 10000 series={}B",
        before.wire_bytes, after.wire_bytes
    );
    assert!(
        after.wire_bytes <= before.wire_bytes,
        "unrelated growth increased die-state wire bytes: {} -> {}",
        before.wire_bytes,
        after.wire_bytes
    );
}

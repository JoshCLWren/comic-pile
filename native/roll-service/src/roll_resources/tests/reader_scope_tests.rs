use super::{ints, Fixture, STORED_EPOCH};
use axum::http::StatusCode;

#[tokio::test]
async fn two_readers_never_see_the_other_readers_die_threads_or_rolls() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let one = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let two = fixture.token("reader-two", "reader-two-jti", STORED_EPOCH);

    let (status, die_one) = fixture.get("/api/v2/roll/die-state", Some(&one)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(die_one["die"], 4);

    let (status, die_two) = fixture.get("/api/v2/roll/die-state", Some(&two)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        die_two["die"], 20,
        "a legacy d50 outcome projects to the approved d20"
    );
    assert!(die_two["last_roll"].is_null());

    let (status, eligible_one) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&one))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ints(&eligible_one, "thread_ids"), vec![10, 20, 30, 40]);

    let (status, eligible_two) = fixture
        .get("/api/v2/roll/eligible-issue-ids", Some(&two))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        ints(&eligible_two, "issue_ids"),
        vec![1100],
        "the reader prerequisite holds thread 120 behind issue 1100"
    );
    assert_eq!(ints(&eligible_two, "thread_ids"), vec![110]);
    assert!(!ints(&eligible_two, "thread_ids").contains(&70));
    // One comic is Read Now: the plan has exactly one face and no vacancies.
    assert_eq!(eligible_two["face_plan"]["comic_count"], 1);
    assert_eq!(eligible_two["face_plan"]["requires_roll"], false);
    assert_eq!(
        eligible_two["face_plan"]["faces"]
            .as_array()
            .expect("faces array")
            .len(),
        1
    );
}

//! The Queue and the blocked explanations read the same facts from the compact
//! load as from the full one.
use crate::{
    auth::AuthenticatedUser,
    db,
    option_inputs::{validated_contained, OptionInputs},
    reading_boundary,
    threads::{thread_upcoming::summarize, ReadingProjection},
    AppState,
};
use std::collections::HashMap;

/// What the Queue shows for each series: its next issue, whether it can be
/// read and every blocker it names (#7787). A finished series may be absent
/// from the compact load; the Queue shows an absent one the same way.
pub(super) fn gates(inputs: &OptionInputs) -> Option<Vec<String>> {
    let validated = validated_contained(inputs.clone()).ok()?;
    let mut states: Vec<_> = crate::reading_eligibility::evaluate(&validated)
        .ok()?
        .into_iter()
        .filter(|(_, state)| state.next_issue_id.is_some())
        .collect();
    states.sort_unstable_by_key(|(thread_id, _)| *thread_id);
    Some(
        states
            .into_iter()
            .map(|(thread_id, state)| {
                let blockers: Vec<_> = state
                    .blockers
                    .iter()
                    .map(|b| {
                        (
                            // The Queue adds the series name to this kind itself.
                            b.kind.strip_prefix("Thread ").map_or(b.kind.as_str(), |_| "series order"),
                            b.list_id,
                            &b.waiting_on_issue_ids,
                            &b.origin,
                            &b.release_date,
                        )
                    })
                    .collect();
                format!(
                    "{thread_id} {:?} {} {blockers:?}",
                    state.next_issue_id, state.eligible
                )
            })
            .collect(),
    )
}

/// The per-page lookup returns what the full snapshot's rows say, and both
/// loads explain each series in the same words. True when a series waits on
/// its own earlier issue.
pub(super) async fn assert_page_facts(
    state: &AppState,
    user: i32,
    compact: &OptionInputs,
    full: &OptionInputs,
) -> bool {
    let Ok(validated) = validated_contained(compact.clone()) else {
        return false;
    };
    let projection = ReadingProjection::build(&validated).expect("projection");
    let threads = full.core.threads.iter().map(|thread| thread.id).collect();
    let facts = projection
        .page_facts(state, user, threads)
        .await
        .expect("page facts");
    let from_full = ReadingProjection::build(&validated_contained(full.clone()).expect("full"))
        .expect("projection");
    let mut series_named = false;
    for thread in &full.core.threads {
        let reasons = projection.reasons(thread.id, &facts, &[]);
        assert_eq!(
            reasons,
            from_full.reasons(thread.id, &facts, &[]),
            "library {user}"
        );
        let own_order = format!("Thread {} series order in", thread.title);
        series_named |= reasons.iter().any(|reason| reason.starts_with(&own_order));
        assert!(
            !reasons.iter().any(|reason| reason.contains("Thread #")),
            "library {user}: {reasons:?}"
        );
    }
    let mut unread = HashMap::new();
    for issue in &full.core.issues {
        if issue.status != "read" && !full.excluded_issue_ids.contains(&issue.id) {
            *unread.entry(issue.thread_id).or_insert(0) += 1;
        }
    }
    assert_eq!(facts.unread_counts, unread, "library {user}");
    let upcoming = summarize(&full.core, &full.excluded_issue_ids, full.as_of_date);
    assert_eq!(facts.upcoming, upcoming, "library {user}");
    let mut upcoming_ids: Vec<i32> = upcoming.into_keys().collect();
    upcoming_ids.sort_unstable();
    assert_eq!(
        projection
            .upcoming_thread_ids(state, user)
            .await
            .expect("upcoming"),
        upcoming_ids,
        "library {user}"
    );
    series_named
}

/// Every series is explained in the same words from both loads (#7864).
/// Returns the states the library covered.
pub(super) async fn assert_explanations(
    state: &AppState,
    user: i32,
    compact: &OptionInputs,
    full: &OptionInputs,
) -> Vec<String> {
    let (Ok(compact), Ok(validated)) = (
        validated_contained(compact.clone()),
        validated_contained(full.clone()),
    ) else {
        return vec![];
    };
    let titles: HashMap<i32, String> = full
        .core
        .threads
        .iter()
        .map(|thread| (thread.id, thread.title.clone()))
        .collect();
    let reader = AuthenticatedUser::for_test(user);
    let mut connection = db::checkout(state).await.expect("connection");
    let tx = connection.transaction().await.expect("transaction");
    let mut answers = vec![];
    for inputs in [&compact, &validated] {
        let explained = reading_boundary::explain(&tx, reader, inputs, &titles)
            .await
            .expect("explanations");
        answers.push(serde_json::to_value(explained).expect("explanations serialize"));
    }
    assert_eq!(answers[0], answers[1], "library {user}");
    let text = answers[0].to_string();
    assert!(!text.contains("Thread #"), "library {user}: {text}");
    let mut covered = vec![];
    for explanation in answers[0].as_object().expect("by series").values() {
        covered.push(format!("explained {}", explanation["state"].as_str().expect("state")));
        for blocker in explanation["blockers"].as_array().expect("blockers") {
            covered.push(format!("explained {}", blocker["kind"].as_str().expect("kind")));
        }
    }
    covered
}

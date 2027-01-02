//! Read Next answers the same from one series' connected graph as from the
//! whole library (#8383).
use super::*;
use crate::read_next::{RollReadNextKind, resolve_read_next};

type Destination = Option<(i32, i32, RollReadNextKind)>;

/// The chosen comic without its labels, which only the full snapshot carries.
fn destination(
    validated: &ValidatedReadingInputs,
    rated: i32,
) -> Result<Destination, String> {
    resolve_read_next(validated, rated)
        .map(|found| found.map(|d| (d.thread_id, d.issue_id, d.kind)))
        .map_err(|error| format!("{error:?}"))
}

#[tokio::test]
async fn the_connected_graph_gives_the_same_read_next_as_the_whole_library() {
    let state = test_support::test_state(2).await.expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    let mut rng = StdRng::seed_from_u64(8383);
    let mut sql = shared_rows();
    for user in 1..=LIBRARIES {
        write_library(&mut sql, user, &mut rng);
    }
    db::checkout(&state)
        .await
        .expect("connection")
        .batch_execute(&sql)
        .await
        .expect("seed random libraries");

    let (mut compared, mut narrowed) = (0, 0);
    let mut kinds = BTreeSet::new();
    for user in 1..=LIBRARIES {
        let full = load_full(&state, user).await;
        let issues: Vec<(i32, bool)> = full
            .core
            .issues
            .iter()
            .map(|issue| (issue.id, issue.status == "read"))
            .collect();
        let series = full.core.threads.len();
        let Ok(full) = validated_contained(full) else {
            continue;
        };
        // Every read issue, one unread issue, and an id the reader lacks.
        let mut rated: Vec<i32> = issues.iter().filter(|i| i.1).map(|i| i.0).collect();
        rated.extend(issues.iter().find(|i| !i.1).map(|i| i.0));
        rated.push((user % LIBRARIES + 1) * 1000);
        for rated in rated {
            let scoped = load_contained_around_issue(&state, AuthenticatedUser::for_test(user), rated)
                .await
                .expect("scoped snapshot");
            narrowed += usize::from(scoped.inputs().core.threads.len() < series);
            let answer = destination(&scoped, rated);
            assert_eq!(
                answer,
                destination(&full, rated),
                "library {user}, rated {rated}"
            );
            compared += 1;
            if let Ok(Some((_, _, kind))) = answer {
                kinds.insert(format!("{kind:?}"));
            }
        }
    }
    // The comparison proves nothing about a shape the generator never built.
    assert_eq!(
        kinds,
        BTreeSet::from(["Prerequisite".into(), "ReadingList".into(), "SameSeries".into()]),
        "of {compared} answers"
    );
    assert!(narrowed > 100, "only {narrowed} of {compared} were narrowed");
}

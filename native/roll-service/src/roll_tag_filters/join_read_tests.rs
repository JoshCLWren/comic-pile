//! #7895/#7899: the route reads tag ids from `roll_tag_filter_tags`.

use super::{load_selection, ANY};
use crate::db;
use crate::test_support;

#[tokio::test]
async fn selection_comes_from_the_join_table_in_ascending_order() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("join read connection");
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES (9895, 'tag-filter-join', NOW());
        INSERT INTO tags (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
        VALUES (98951, 'b', 'b', 'global', NULL, 'red', NOW(), NOW()),
               (98952, 'a', 'a', 'global', NULL, 'red', NOW(), NOW()),
               (98953, 'c', 'c', 'global', NULL, 'red', NOW(), NOW());
        INSERT INTO roll_tag_filters (user_id, include_mode, updated_at)
        VALUES (9895, 'any', NOW());
        INSERT INTO roll_tag_filter_tags (user_id, tag_id, mode)
        VALUES (9895, 98951, 'include'),
               (9895, 98952, 'include'),
               (9895, 98952, 'exclude'),
               (9895, 98953, 'exclude');
        "#,
    )
    .await
    .expect("seed filter");
    let selection = load_selection(&conn, 9895).await.expect("selection");
    assert_eq!(selection.include_mode, ANY);
    assert_eq!(selection.include_tag_ids, vec![98951, 98952]);
    // A tag in both modes stays in both; exclusion wins later in evaluation.
    assert_eq!(selection.exclude_tag_ids, vec![98952, 98953]);

    // Replacing the join rows replaces the selection.
    conn.batch_execute(
        "DELETE FROM roll_tag_filter_tags WHERE user_id = 9895 AND tag_id = 98951;
         INSERT INTO roll_tag_filter_tags (user_id, tag_id, mode) VALUES (9895, 98953, 'include');",
    )
    .await
    .expect("change join rows");
    let joined = load_selection(&conn, 9895).await.expect("join selection");
    assert_eq!(joined.include_tag_ids, vec![98952, 98953]);
    assert_eq!(joined.exclude_tag_ids, vec![98952, 98953]);

    let absent = load_selection(&conn, 9896).await.expect("absent setting");
    assert_eq!(absent.include_mode, ANY);
    assert!(absent.include_tag_ids.is_empty() && absent.exclude_tag_ids.is_empty());
}

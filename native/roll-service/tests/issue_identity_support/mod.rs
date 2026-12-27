//! Typed receipt assertions for the large CBL adoption replay test (#7648, #7661).

use deadpool_postgres::Object;
use serde_json::Value;

/// Assert that the durable adoption receipt keeps the canonical list, request
/// fingerprint, and every typed position and overlap decision that rebuilds the
/// committed response.
pub async fn assert_large_adoption_receipt(
    conn: &Object,
    source_list_id: i32,
    list_id: i64,
    created: &[Value],
    reused: &[Value],
    response: &Value,
) {
    let receipt = conn
        .query_one(
            "SELECT custom_cbl_list_id, request_fingerprint
             FROM cbl_adoption_receipts WHERE cbl_source_list_id = $1",
            &[&source_list_id],
        )
        .await
        .unwrap();
    assert_eq!(
        receipt.get::<_, Option<i32>>(0),
        Some(list_id as i32),
        "receipt must keep its canonical Reading List"
    );
    assert!(
        !receipt.get::<_, String>(1).is_empty(),
        "receipt must keep its request fingerprint"
    );
    let typed_created: Vec<i64> = conn
        .query(
            "SELECT p.position
             FROM cbl_adoption_receipt_positions p
             JOIN cbl_adoption_receipts r ON r.id = p.receipt_id
             WHERE r.cbl_source_list_id = $1 AND p.outcome = 'created'
             ORDER BY p.ordinal",
            &[&source_list_id],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| i64::from(row.get::<_, i32>(0)))
        .collect();
    let expected_created: Vec<i64> = created
        .iter()
        .map(|value| value.as_i64().unwrap())
        .collect();
    assert_eq!(
        typed_created, expected_created,
        "typed created positions must preserve the response"
    );
    let typed_reused: Vec<i64> = conn
        .query(
            "SELECT p.position
             FROM cbl_adoption_receipt_positions p
             JOIN cbl_adoption_receipts r ON r.id = p.receipt_id
             WHERE r.cbl_source_list_id = $1 AND p.outcome = 'reused'
             ORDER BY p.ordinal",
            &[&source_list_id],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| i64::from(row.get::<_, i32>(0)))
        .collect();
    let expected_reused: Vec<i64> = reused.iter().map(|value| value.as_i64().unwrap()).collect();
    assert_eq!(
        typed_reused, expected_reused,
        "typed reused positions must preserve the response"
    );
    let typed_overlaps: Vec<String> = conn
        .query(
            "SELECT d.overlap_id || ':' || d.choice
             FROM cbl_adoption_receipt_overlap_decisions d
             JOIN cbl_adoption_receipts r ON r.id = d.receipt_id
             WHERE r.cbl_source_list_id = $1 ORDER BY d.ordinal",
            &[&source_list_id],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    let expected_overlaps: Vec<String> = response["overlap_decisions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|value| {
            format!(
                "{}:{}",
                value["overlap_id"].as_str().unwrap(),
                value["choice"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(
        typed_overlaps, expected_overlaps,
        "typed overlap decisions must preserve the response"
    );
}

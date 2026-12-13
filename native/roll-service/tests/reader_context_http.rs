#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for `GET /api/v2/issues/{issue_id}/reader-context`:
//! series analytics, crossovers, the local chain and its edges, plus the
//! personal read and rating dates on each issue row (#6875).
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

mod reader_context_support;

use axum::http::StatusCode;
use reader_context_support::*;
use serde_json::{json, Value};

/// Fixed clock for seeded events, so date assertions are exact.
const NOON: &str = "2026-12-01T12:00:00Z";

#[tokio::test]
async fn reader_context_reports_series_crossovers_local_chain_and_edges() {
    let (state, token, csrf, user_id, _guard) = setup_user("irs-ctx").await;
    let (_t2, _c2, user2) = register_extra_user(&state, "irs-ctx2").await;
    let conn = state.pool.get().await.unwrap();
    let (main, m) = series(
        &conn,
        user_id,
        "Saga",
        1,
        "active",
        &[
            ("1", "read"),
            ("2", "read"),
            ("3", "unread"),
            ("4", "unread"),
            ("5", "unread"),
            ("6", "unread"),
        ],
    )
    .await;
    let (side, s) = series(
        &conn,
        user_id,
        "Side Story",
        2,
        "active",
        &[("1", "read"), ("2", "unread")],
    )
    .await;
    let (foreign, fo) = series(&conn, user2, "Foreign Saga", 1, "active", &[("1", "read")]).await;

    // Confirmed ComicVine volume 4050 on the current issue; two read siblings share it.
    for (issue_id, confirmed, metadata) in [
        (
            m[2],
            "confirmed",
            json!({"volume": {"id": "4050", "name": " Saga "}}),
        ),
        (m[0], "confirmed", json!({"volume_id": 4050})),
        (s[0], "confirmed", json!({"volume": {"id": 4050}})),
        (m[1], "candidate", json!({"volume": {"id": 4050}})),
        (fo[0], "confirmed", json!({"volume": {"id": 4050}})),
    ] {
        let ext_id = format!("cv-{issue_id}");
        let identity: i32 = conn
            .query_one(
                "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                 VALUES ('comicvine', 'issue', $1, $2::text::json, NOW(), NOW()) RETURNING id",
                &[&ext_id, &metadata.to_string()],
            )
            .await
            .unwrap()
            .get(0);
        conn.execute(
            "INSERT INTO issue_external_identity_mappings
                 (issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
             VALUES ($1, $2, $3, '{}'::json, NOW(), NOW())",
            &[&issue_id, &identity, &confirmed],
        )
        .await
        .unwrap();
    }
    // Latest rate event wins per issue; ties on timestamp resolve by id.
    for (issue_id, thread_id, rating, minutes_ago) in [
        (m[0], main, 2.0_f64, 30),
        (m[0], main, 4.5, 20),
        (s[0], side, 3.0, 10),
        (m[1], main, 5.0, 5),
        (m[3], main, 1.5, 1),
        (fo[0], foreign, 1.0, 1),
    ] {
        let owner = if thread_id == foreign { user2 } else { user_id };
        conn.execute(
            "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, rating)
             VALUES ('rate', $6::text::timestamptz - ($5::int * INTERVAL '1 minute'), $1, $2, $3, $4)",
            &[&owner, &thread_id, &issue_id, &rating, &minutes_ago, &NOON],
        )
        .await
        .unwrap();
    }
    // Crossovers: exact members and a thread-level group.
    let exact: i32 = conn
        .query_one("INSERT INTO dependency_groups (user_id, name, created_at) VALUES ($1, 'Event A', NOW()) RETURNING id", &[&user_id])
        .await
        .unwrap()
        .get(0);
    for issue_id in [m[2], m[4], s[0]] {
        conn.execute(
            "INSERT INTO dependency_group_memberships (group_id, issue_id) VALUES ($1, $2)",
            &[&exact, &issue_id],
        )
        .await
        .unwrap();
    }
    let whole: i32 = conn
        .query_one("INSERT INTO dependency_groups (user_id, name, created_at) VALUES ($1, 'Annual Run', NOW()) RETURNING id", &[&user_id])
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO dependency_group_memberships (group_id, thread_id) VALUES ($1, $2)",
        &[&whole, &main],
    )
    .await
    .unwrap();
    // Edges: a dependency into the current issue, a continuity rule out of it.
    let dep = dependency(&conn, s[0], m[2], Some("read first")).await;
    let rule: i32 = conn
        .query_one(
            "INSERT INTO continuity_rules (user_id, source_type, source_id, target_type, target_id, satisfaction_type, created_at, updated_at)
             VALUES ($1, 'issue', $2, 'issue', $3, 'item_read', NOW(), NOW()) RETURNING id",
            &[&user_id, &m[2], &s[1]],
        )
        .await
        .unwrap()
        .get(0);

    let (status, body) = send(
        &state,
        get(
            &format!("/api/v2/issues/{}/reader-context", m[2]),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    // Series: m[0] (4.5 after correction), m[1] is only a candidate so excluded; s[0] 3.0.
    assert_eq!(body["issue_id"], m[2]);
    assert_eq!(
        body["series"],
        json!({
            "identity_source": "comicvine",
            "canonical_series_id": "4050",
            "series_name": "Saga",
            "average_rating": 3.75,
            "ratings_count": 2,
            "previous_issue": {
                "issue_id": m[1], "issue_number": "2", "rating": 5.0,
                "read_at": null, "rated_at": "2026-12-01T11:55:00.000Z"
            },
            "recent_ratings": [
                {"issue_id": s[0], "issue_number": "1", "rating": 3.0,
                 "read_at": null, "rated_at": "2026-12-01T11:50:00.000Z"},
                {"issue_id": m[0], "issue_number": "1", "rating": 4.5,
                 "read_at": null, "rated_at": "2026-12-01T11:40:00.000Z"}
            ],
            "highest_rating": 4.5,
            "lowest_rating": 3.0
        })
    );
    assert_eq!(
        body["crossovers"],
        json!([
            {
                "id": whole, "name": "Annual Run", "applies_to_current_issue": true,
                "membership_kind": "thread",
                "next_member": {"issue_id": m[3], "issue_number": "4"},
                "average_rating": null, "ratings_count": 0, "read_count": 0
            },
            {
                "id": exact, "name": "Event A", "applies_to_current_issue": true,
                "membership_kind": "issue",
                "next_member": {"issue_id": m[4], "issue_number": "5"},
                "average_rating": 3.0, "ratings_count": 1, "read_count": 1
            }
        ])
    );
    let local = body["local_chain"]["issues"].as_array().unwrap();
    assert_eq!(
        local
            .iter()
            .map(|i| i["issue_number"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["1", "2", "3", "4", "5"]
    );
    assert_eq!(
        local
            .iter()
            .map(|i| i["relation"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["previous", "previous", "current", "next", "future"]
    );
    assert_eq!(local[3]["rating"], 1.5);
    assert_eq!(local[3]["rated_at"], "2026-12-01T11:59:00.000Z");
    assert_eq!(local[4]["rated_at"], Value::Null);
    assert_eq!(
        local[2]["crossover_memberships"],
        json!([{"id": whole, "name": "Annual Run"}, {"id": exact, "name": "Event A"}])
    );
    assert_eq!(
        local[3]["crossover_memberships"],
        json!([{"id": whole, "name": "Annual Run"}])
    );

    let edges = body["local_chain"]["edges"].as_array().unwrap();
    assert_eq!(edges.len(), 2);
    // "continuity" sorts before "dependency".
    assert_eq!(
        edges[0],
        json!({
            "id": rule, "kind": "continuity",
            "source_issue_id": m[2], "target_issue_id": s[1],
            "source_thread_id": main, "target_thread_id": side,
            "source_label": "Saga #3", "target_label": "Side Story #2",
            "source_issue_number": "3", "target_issue_number": "2",
            "source_thread_title": "Saga", "target_thread_title": "Side Story",
            "source_status": "unread", "target_status": "unread",
            "note": null,
            "explanation": "Saga #3 must be read before Side Story #2"
        })
    );
    assert_eq!(edges[1]["id"], dep);
    assert_eq!(edges[1]["kind"], "dependency");
    assert_eq!(edges[1]["note"], "read first");
    assert_eq!(edges[1]["explanation"], "You must read Side Story #1 first");

    // An issue with no confirmed identity reports `unavailable` and an empty series.
    let (status, body) = send(
        &state,
        get(
            &format!("/api/v2/issues/{}/reader-context", m[5]),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["series"],
        json!({
            "identity_source": "unavailable", "canonical_series_id": null, "series_name": null,
            "average_rating": null, "ratings_count": 0,
            "previous_issue": {
                "issue_id": m[4], "issue_number": "5", "rating": null,
                "read_at": null, "rated_at": null
            },
            "recent_ratings": [], "highest_rating": null, "lowest_rating": null
        })
    );
    assert_eq!(body["crossovers"][0]["next_member"], Value::Null);
    assert_eq!(body["local_chain"]["issues"].as_array().unwrap().len(), 3);
}

/// Seed a confirmed ComicVine issue identity in volume `volume` for `issue_id`.
async fn confirm_volume(conn: &Conn, issue_id: i32, volume: i64) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'issue', $1, $2::text::json, NOW(), NOW()) RETURNING id",
            &[&format!("cv-{issue_id}"), &json!({"volume": {"id": volume}}).to_string()],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
             (issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
         VALUES ($1, $2, 'confirmed', '{}'::json, NOW(), NOW())",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn reader_context_rows_carry_actual_read_and_rating_dates() {
    let (state, token, csrf, user_id, _guard) = setup_user("ctx-dates").await;
    let conn = state.pool.get().await.unwrap();
    let (thread, t) = series(
        &conn,
        user_id,
        "Dated Run",
        1,
        "active",
        &[
            ("1", "unread"),
            ("2", "read"),
            ("3", "read"),
            ("4", "unread"),
            ("5", "unread"),
        ],
    )
    .await;
    for issue_id in [t[0], t[2], t[3]] {
        confirm_volume(&conn, issue_id, 6875).await;
    }

    // #1 is read and rated through the real write path, its read time is then
    // moved back to Dec 8, 2025, and only its rating is edited afterwards: the edit
    // must not masquerade as a new read.
    let patch = |rating: f64, key: &str| {
        authed(
            "PATCH",
            &format!("/api/v2/issues/{}", t[0]),
            &token,
            &csrf,
            Some(json!({"status": "read", "rating": rating, "idempotency_key": key})),
        )
    };
    let (status, body) = send(&state, patch(3.0, "ctx-dates-read")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    conn.execute(
        "UPDATE issues SET read_at = '2025-12-08T15:00:00Z' WHERE id = $1",
        &[&t[0]],
    )
    .await
    .unwrap();
    let (status, body) = send(&state, patch(4.5, "ctx-dates-edit")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let edited: chrono::DateTime<chrono::Utc> = conn
        .query_one(
            "SELECT max(\"timestamp\") FROM events WHERE type = 'rate' AND issue_id = $1",
            &[&t[0]],
        )
        .await
        .unwrap()
        .get(0);
    let edited = edited.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // #2: read late on Dec 10 in Chicago (Dec 11 UTC), never rated.
    conn.execute(
        "UPDATE issues SET read_at = '2026-12-11T05:30:00Z' WHERE id = $1",
        &[&t[1]],
    )
    .await
    .unwrap();
    // #3: legacy read with no recorded read time, rated at noon. A later
    // rating that was undone is not the effective rating, so not its date.
    for (rating, minutes_later, context) in [
        (2.0_f64, 0, None),
        (
            5.0,
            30,
            Some(json!({"undone_by_snapshot_id": 1}).to_string()),
        ),
    ] {
        conn.execute(
            "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, rating, context)
             VALUES ('rate', $1::text::timestamptz + ($2::int * INTERVAL '1 minute'), $3, $4, $5, $6, $7::text::json)",
            &[&NOON, &minutes_later, &user_id, &thread, &t[2], &rating, &context],
        )
        .await
        .unwrap();
    }

    let (status, body) = send(
        &state,
        get(
            &format!("/api/v2/issues/{}/reader-context", t[3]),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body["series"]["previous_issue"],
        json!({
            "issue_id": t[2], "issue_number": "3", "rating": 2.0,
            "read_at": null, "rated_at": "2026-12-01T12:00:00.000Z"
        })
    );
    assert_eq!(
        body["series"]["recent_ratings"],
        json!([
            {"issue_id": t[0], "issue_number": "1", "rating": 4.5,
             "read_at": "2025-12-08T15:00:00.000Z", "rated_at": edited},
            {"issue_id": t[2], "issue_number": "3", "rating": 2.0,
             "read_at": null, "rated_at": "2026-12-01T12:00:00.000Z"}
        ])
    );
    assert!(edited.as_str() > "2025-12-08T15:00:00.000Z", "{edited}");
    let dates: Vec<(Value, Value, Value)> = body["local_chain"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["issue_number"].clone(),
                i["read_at"].clone(),
                i["rated_at"].clone(),
            )
        })
        .collect();
    assert_eq!(
        dates,
        vec![
            (json!("2"), json!("2026-12-11T05:30:00.000Z"), Value::Null),
            (json!("3"), Value::Null, json!("2026-12-01T12:00:00.000Z")),
            (json!("4"), Value::Null, Value::Null),
            (json!("5"), Value::Null, Value::Null),
        ]
    );
}

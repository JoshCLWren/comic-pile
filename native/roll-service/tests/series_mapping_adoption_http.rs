#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression for series-level ComicVine mapping of an
//! adoption-created series (#6259, #6344).
//!
//! CBL adoption names the thread it creates `CBL: <series> (<launch year>)`,
//! and appends ` (run N)` when the same series is adopted twice. The Queue
//! bootstrap plan must accept that decoration through the same preview+commit
//! route without renaming the thread, while an unrelated volume stays visible
//! only as reviewable mismatch evidence: an available preview with a token,
//! verified rows, no pre-selection and no writes. Both drive the mounted
//! router against the canonical disposable PostgreSQL schema with a synthetic
//! volume roster, and hard-fail without `RUST_ROLL_TEST_DATABASE_URL`.

mod series_mapping_support;

use axum::http::StatusCode;
use serde_json::{json, Value};
use series_mapping_support::{
    assert_no_mapping_writes, clear_roster, confirmed_external_id, confirmed_identity,
    confirmed_ids, default_selected_row_ids, install_roster, post_json, series_link_saved,
    setup_adoption, setup_mapping, thread_title, unread_count, Ctx,
};

// The DB harness lives in the shared support module; keep the authoritative
// markers in this crate for scripts/check_native_route_db_tests.mjs, which
// scans top-level test files only.
#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str = "test_support::test_state test_support::reset_for_test";

const PREVIEW_URI: &str = "/api/v2/seriesMappings:preview";
const COMMIT_URI: &str = "/api/v2/series-mapping-commits";

/// The reported production title: the series was created by adopting it from a
/// CBL list, so ComicPile named it, not the reader.
const ADOPTION_TITLE: &str = "CBL: Cosmic Odyssey (1988)";
/// The real ComicVine volume name for that series.
const VOLUME_NAME: &str = "Cosmic Odyssey";
/// A second adoption of the same series keeps the year and adds a run marker.
const ADOPTION_RUN_TITLE: &str = "CBL: Cosmic Odyssey (1988) (run 2)";
const ISSUE_COUNT: i32 = 4;
const ISSUE_NUMBERS: [&str; ISSUE_COUNT as usize] = ["1", "2", "3", "4"];

/// Numbered roster entries with distinct provider ids and covers.
fn adoption_entries(first: i64) -> Vec<(&'static str, i64)> {
    ISSUE_NUMBERS
        .iter()
        .enumerate()
        .map(|(index, number)| (*number, first + index as i64 + 1))
        .collect()
}

/// POST the Queue bootstrap preview exactly as `useQueueSeriesMapping` does.
async fn preview(ctx: &Ctx, external_id: &str) -> Value {
    let (status, body) = post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        PREVIEW_URI,
        json!({
            "origin_issue_id": ctx.issue_ids[0],
            "provider": "comicvine",
            "provider_series_external_id": external_id,
            "scope_mode": "queue_thread_bootstrap",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn commit(
    ctx: &Ctx,
    preview_token: &str,
    key: &str,
    approved: Vec<String>,
) -> (StatusCode, Value) {
    post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        COMMIT_URI,
        json!({
            "preview_token": preview_token,
            "idempotency_key": key,
            "approved_row_ids": approved,
        }),
    )
    .await
}

/// The defect #6259: mapping the correct volume to a series named by CBL
/// adoption must load an available, exact-match preview.
#[tokio::test]
async fn adoption_titled_series_maps_to_its_real_comicvine_volume() {
    let ctx = setup_adoption(ADOPTION_TITLE, ISSUE_COUNT).await;
    let volume = "4050-6259-cosmic-odyssey";
    install_roster(volume, VOLUME_NAME, 1988, &adoption_entries(501_000));

    let body = preview(&ctx, volume).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    assert_eq!(body["scope"]["origin_issue_id"], json!(ctx.issue_ids[0]));
    assert!(
        body["preview_token"].is_string(),
        "an available scope must issue a token: {body}"
    );
    assert_eq!(
        body["counts"]["safe_exact_match"],
        json!(ISSUE_COUNT),
        "{body}"
    );
    assert_eq!(
        body["rows"].as_array().map(Vec::len),
        Some(ISSUE_COUNT as usize),
        "{body}"
    );
    assert!(
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["thread_id"].as_i64() == Some(i64::from(ctx.thread_id))),
        "every owned row stays owned: {body}"
    );
    assert_no_mapping_writes(&ctx.state).await;
    clear_roster(volume);
}

/// A repeated adoption of the same series carries the extra " (run N)" marker.
#[tokio::test]
async fn repeated_adoption_title_maps_to_its_real_comicvine_volume() {
    let ctx = setup_adoption(ADOPTION_RUN_TITLE, ISSUE_COUNT).await;
    let volume = "4050-6259-cosmic-odyssey-run-2";
    install_roster(volume, VOLUME_NAME, 1988, &adoption_entries(502_000));

    let body = preview(&ctx, volume).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    clear_roster(volume);
}

/// The identity gate itself must survive: tolerating the adoption prefix must
/// not silently confirm any volume for the series. An unrelated volume loads
/// reviewable mismatch evidence instead — visible verified rows, a token for
/// the explicitly selected volume, but no pre-selection and no writes.
#[tokio::test]
async fn unrelated_volume_loads_reviewable_rows_for_an_adoption_titled_series() {
    let ctx = setup_adoption(ADOPTION_TITLE, ISSUE_COUNT).await;
    let volume = "4050-6259-unrelated";
    install_roster(
        volume,
        "An Unrelated Comic",
        1988,
        &adoption_entries(503_000),
    );

    let body = preview(&ctx, volume).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{body}"
    );
    assert!(
        body["preview_token"].is_string(),
        "an explicitly selected volume must issue a token: {body}"
    );
    assert_eq!(
        body["rows"].as_array().map(Vec::len),
        Some(ISSUE_COUNT as usize),
        "verified rows stay visible: {body}"
    );
    assert_eq!(
        body["counts"]["safe_exact_match"],
        json!(ISSUE_COUNT),
        "{body}"
    );
    assert!(
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["default_selected"] == json!(false)),
        "no row may be pre-selected on a mismatched title: {body}"
    );
    assert_no_mapping_writes(&ctx.state).await;
    clear_roster(volume);
}

/// #6344 criterion 2 (adoption decoration): the decorated thread title maps
/// through the same preview+commit route, persists provider identities and
/// covers, and never renames the thread.
#[tokio::test]
async fn adoption_decorated_title_commits_through_the_same_route() {
    let ctx = setup_adoption(ADOPTION_TITLE, ISSUE_COUNT).await;
    let volume = "4050-6259-cosmic-odyssey-commit";
    install_roster(volume, VOLUME_NAME, 1988, &adoption_entries(504_000));

    let body = preview(&ctx, volume).await;
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    let token = body["preview_token"].as_str().expect("token").to_string();
    let approved = default_selected_row_ids(&body);
    assert_eq!(approved.len(), ISSUE_COUNT as usize, "{body}");

    let (status, committed) = commit(&ctx, &token, "adoption-decorated-commit", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    assert_eq!(
        thread_title(&ctx.state, ctx.thread_id).await,
        ADOPTION_TITLE,
        "the adoption-decorated title is never rewritten"
    );
    assert!(
        series_link_saved(&ctx.state, ctx.thread_id, volume).await,
        "the selected series identity is saved"
    );
    assert_eq!(
        unread_count(&ctx.state, ctx.thread_id).await,
        i64::from(ISSUE_COUNT),
        "reading state and order stay untouched"
    );
    for (index, issue_id) in ctx.issue_ids.iter().enumerate() {
        let number = index + 1;
        let (external_id, cover) = confirmed_identity(&ctx.state, *issue_id)
            .await
            .expect("a verified row must persist its provider identity");
        assert_eq!(
            external_id,
            format!("{volume}-issue-{number}"),
            "issue {number} keeps its unique provider id"
        );
        assert_eq!(
            cover.as_deref(),
            Some(format!("https://comicvine.example/{volume}/{number}.jpg").as_str()),
            "issue {number} keeps its verified cover"
        );
    }
    clear_roster(volume);
}

/// #6345: five issues of one reader-defined thread may keep identities,
/// covers and volume provenance from four different provider volumes. The
/// identities are per issue; nothing about the local thread is reorganised,
/// and remapping one issue leaves the other four untouched.
#[tokio::test]
async fn five_issues_keep_four_volume_provenances_in_one_thread() {
    let numbers = ["1", "2", "1/2", "Annual 1", "One-Shot 1"];
    let ctx = setup_mapping("mixed-five-volumes", "X-Men — Legacy", &numbers).await;
    let volume = "4050-6345-five-regular";
    install_roster(
        volume,
        "X-Men: Legacy",
        1991,
        &[("1", 940_001), ("2", 940_002)],
    );

    // The regular issues are mapped by the reviewable series-mapping route.
    let body = preview(&ctx, volume).await;
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    let token = body["preview_token"].as_str().expect("token").to_owned();
    let approved = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            let issue = row["issue_id"].as_i64().unwrap();
            ctx.issue_ids
                .iter()
                .take(2)
                .any(|id| i64::from(*id) == issue)
        })
        .map(|row| row["row_id"].as_str().unwrap().to_owned())
        .collect();
    // A deliberate alias needs explicit selection, which is what the reader
    // supplies here; the unapproved rows stay untouched.
    let (status, committed) = commit(&ctx, &token, "mixed-five-partial", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    assert_eq!(
        committed["confirmed_issue_ids"].as_array().unwrap().len(),
        2
    );
    // The test roster carries covers but no volume object; production roster
    // rows do. Seed the same volume provenance the live provider supplies.
    {
        let conn = ctx.state.pool.get().await.unwrap();
        for (issue_id, number) in [(ctx.issue_ids[0], "1"), (ctx.issue_ids[1], "2")] {
            conn.execute(
                "UPDATE external_identities e SET metadata_json = \
                    jsonb_set(e.metadata_json::jsonb, '{volume}', $2::text::jsonb)::json \
                 WHERE e.id = (SELECT external_identity_id \
                               FROM issue_external_identity_mappings \
                               WHERE issue_id = $1 AND status = 'confirmed')",
                &[
                    &issue_id,
                    &json!({"id": volume, "name": "X-Men: Legacy", "issue": number}).to_string(),
                ],
            )
            .await
            .unwrap();
        }
        drop(conn);
    }

    // The half issue, annual and one-shot each get their own provider volume
    // through the existing exact-issue controls. Their provenance is stored on
    // the issue identity, not on the thread.
    for (issue_id, provider_id, other_volume) in [
        (ctx.issue_ids[2], "940003", "4050-6345-five-half"),
        (ctx.issue_ids[3], "940004", "4050-6345-five-annual"),
        (ctx.issue_ids[4], "940005", "4050-6345-five-one-shot"),
    ] {
        let (status, response) = post_json(
            &ctx.state,
            &ctx.token,
            &ctx.csrf,
            &format!("/api/v2/comicvine/issues/{issue_id}/identity:confirm"),
            json!({"comicvine_issue_id": provider_id.parse::<i32>().unwrap()}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{response}");
        let conn = ctx.state.pool.get().await.unwrap();
        conn.execute(
            "UPDATE external_identities SET metadata_json = $2::text::json \
             WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = $1",
            &[
                &provider_id,
                &json!({
                    "volume": {"id": other_volume, "name": format!("Volume {other_volume}")},
                    "primary_image": format!("https://comicvine.example/{other_volume}.jpg"),
                })
                .to_string(),
            ],
        )
        .await
        .unwrap();
        drop(conn);
    }

    let conn = ctx.state.pool.get().await.unwrap();
    let provenances: Vec<(i32, String, Option<String>, Option<String>)> = conn
        .query(
            "SELECT i.id, e.external_id, \
                    e.metadata_json->>'primary_image' AS cover, \
                    COALESCE(e.metadata_json->>'volume_id', e.metadata_json->'volume'->>'id') AS volume \
             FROM issues i \
             JOIN issue_external_identity_mappings m ON m.issue_id = i.id AND m.status = 'confirmed' \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE i.thread_id = $1 ORDER BY i.position, i.id",
            &[&ctx.thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| {
            (
                row.get(0),
                row.get(1),
                row.get::<_, Option<String>>(2),
                row.get::<_, Option<String>>(3),
            )
        })
        .collect();
    assert_eq!(
        provenances
            .iter()
            .map(|(id, external, cover, volume)| (
                *id,
                external.as_str(),
                cover.as_deref(),
                volume.as_deref()
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                ctx.issue_ids[0],
                format!("{volume}-issue-1").as_str(),
                Some(format!("https://comicvine.example/{volume}/1.jpg").as_str()),
                Some("4050-6345-five-regular")
            ),
            (
                ctx.issue_ids[1],
                format!("{volume}-issue-2").as_str(),
                Some(format!("https://comicvine.example/{volume}/2.jpg").as_str()),
                Some("4050-6345-five-regular")
            ),
            (
                ctx.issue_ids[2],
                "940003",
                Some("https://comicvine.example/4050-6345-five-half.jpg"),
                Some("4050-6345-five-half")
            ),
            (
                ctx.issue_ids[3],
                "940004",
                Some("https://comicvine.example/4050-6345-five-annual.jpg"),
                Some("4050-6345-five-annual")
            ),
            (
                ctx.issue_ids[4],
                "940005",
                Some("https://comicvine.example/4050-6345-five-one-shot.jpg"),
                Some("4050-6345-five-one-shot")
            ),
        ],
        "every issue keeps its own provider id, cover and volume"
    );

    async fn structural(conn: &deadpool_postgres::Object, thread_id: i32) -> Value {
        conn.query_one(
            "SELECT json_build_object( \
                'title', title, 'position', queue_position, 'status', status, \
                'progress', reading_progress, 'total', total_issues, \
                'remaining', issues_remaining, 'next', next_unread_issue_id, \
                'issues', (SELECT array_agg(id || ':' || issue_number || ':' || \
                                           position || ':' || status || ':' || \
                                           COALESCE(read_at::text, '') ORDER BY position, id) \
                           FROM issues WHERE thread_id = $1), \
                'deps', (SELECT count(*) FROM dependencies d JOIN issues i \
                          ON i.id = d.source_issue_id OR i.id = d.target_issue_id \
                          WHERE i.thread_id = $1), \
                'order', (SELECT count(*) FROM reading_order_items WHERE thread_id = $1)) \
             FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get::<_, Value>(0)
    }
    let before = structural(&conn, ctx.thread_id).await;
    drop(conn);

    // Remapping one issue never touches the other four identities or covers.
    let (status, replaced) = post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        &format!(
            "/api/v2/comicvine/issues/{}/identity:replace",
            ctx.issue_ids[4]
        ),
        json!({"comicvine_issue_id": 940_015, "reason": "wrong volume"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{replaced}");
    let conn = ctx.state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE external_identities SET metadata_json = $2::text::json \
         WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = $1",
        &[
            &"940015",
            &json!({"volume": {"id": "4050-6345-five-one-shot-v2"},
                    "primary_image": "https://comicvine.example/replacement.jpg"})
            .to_string(),
        ],
    )
    .await
    .unwrap();
    let after = structural(&conn, ctx.thread_id).await;
    assert_eq!(
        before, after,
        "remapping one issue never reorders or renames the thread"
    );
    drop(conn);
    let conn = ctx.state.pool.get().await.unwrap();
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1, "no second thread is created");
    drop(conn);
    for (issue_id, expected) in [
        (ctx.issue_ids[0], format!("{volume}-issue-1")),
        (ctx.issue_ids[1], format!("{volume}-issue-2")),
        (ctx.issue_ids[2], "940003".to_owned()),
        (ctx.issue_ids[3], "940004".to_owned()),
    ] {
        let (external_id, cover) = confirmed_identity(&ctx.state, issue_id)
            .await
            .expect("the issue keeps its confirmed identity");
        assert_eq!(external_id, expected);
        assert!(cover.is_some(), "the issue keeps its own cover");
    }
    clear_roster(volume);
}

/// #6345: reopening a volume after issues were explicitly mapped to other
/// volumes keeps those mappings visible as already mapped. The plan stays
/// available, no cross-volume row is reported as a conflict requiring repair,
/// and committing a still-unmapped row never overwrites an existing identity.
#[tokio::test]
async fn other_volume_mappings_stay_already_mapped_when_a_volume_is_reopened() {
    let ctx = setup_mapping("mixed-volume-reopen", "X-Men", &["1", "2", "3", "4"]).await;
    let volume = "4050-6345-regular";
    install_roster(volume, "X-Men", 1991, &adoption_entries(920_000));

    let body = preview(&ctx, volume).await;
    assert_eq!(body["scope"]["status"], "available", "{body}");
    let token = body["preview_token"].as_str().expect("token").to_owned();
    let row_ids: Vec<String> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            let issue = row["issue_id"].as_i64().unwrap();
            ctx.issue_ids
                .iter()
                .take(2)
                .any(|id| i64::from(*id) == issue)
        })
        .map(|row| row["row_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(row_ids.len(), 2, "{body}");
    let (status, committed) = commit(&ctx, &token, "mixed-volume-first-commit", row_ids).await;
    assert_eq!(status, StatusCode::OK, "{committed}");

    // Explicitly map issue 3 to a separate annual volume. The regular issue 1
    // stays untouched, and this issue gets its own provider id and cover.
    let (status, confirmed) = post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        &format!(
            "/api/v2/comicvine/issues/{}/identity:confirm",
            ctx.issue_ids[2]
        ),
        json!({"comicvine_issue_id": 940_003}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{confirmed}");
    let conn = ctx.state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE external_identities \
            SET metadata_json = '{\"volume\":{\"id\":\"4050-6345-annual\",\"name\":\"X-Men Annual\"},\"primary_image\":\"https://comicvine.example/annual.jpg\"}'::json \
         WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '940003'",
        &[],
    )
    .await
    .unwrap();
    drop(conn);

    let reopened = preview(&ctx, volume).await;
    assert_eq!(reopened["scope"]["status"], "available", "{reopened}");
    let annual_row = reopened["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["issue_id"] == json!(ctx.issue_ids[2]))
        .expect("the annual-mapped issue stays in the preview");
    assert_eq!(annual_row["current_mapping_status"], "confirmed");
    assert_eq!(annual_row["external_id"], "940003");
    assert!(
        !matches!(
            annual_row["classification"].as_str(),
            Some("needs_review_conflict") | Some("unresolved")
        ),
        "a mapping from another volume is already mapped, not a repair error: {annual_row}"
    );

    // Commit the remaining regular issue; the annual identity survives.
    let remaining = reopened["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["issue_id"] == json!(ctx.issue_ids[3]))
        .expect("the unmatched regular issue is actionable")["row_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, second) =
        commit(&ctx, &token, "mixed-volume-second-commit", vec![remaining]).await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(
        confirmed_external_id(&ctx.state, ctx.issue_ids[2])
            .await
            .as_deref(),
        Some("940003"),
        "the annual identity is never overwritten"
    );
    assert_eq!(thread_title(&ctx.state, ctx.thread_id).await, "X-Men");
    assert_eq!(unread_count(&ctx.state, ctx.thread_id).await, 4);
    clear_roster(volume);
}

/// #6343: a conflicting confirmed mapping must not discard the still-valid
/// approved rows. The conflicting row is refused before any write and its
/// existing mapping is never replaced.
#[tokio::test]
async fn approved_rows_commit_past_a_conflicting_confirmed_mapping() {
    let ctx = setup_adoption(ADOPTION_TITLE, ISSUE_COUNT).await;
    let volume = "4050-6343-adoption-commit";
    install_roster(volume, VOLUME_NAME, 1988, &adoption_entries(505_000));
    let body = preview(&ctx, volume).await;
    let token = body["preview_token"].as_str().unwrap();
    let issue_ids: Vec<i32> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["issue_id"].as_i64().map(|id| id as i32))
        .collect();
    let id = |issue: i32| {
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["issue_id"] == json!(issue))
            .unwrap()["row_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = id(issue_ids[0]);

    // A concurrent writer confirmed issue #1 to a different identity between
    // preview and commit. That row is refused; its mapping is never replaced.
    let conn = ctx.state.pool.get().await.unwrap();
    let conflicting: i32 = conn
        .query_one(
            "INSERT INTO external_identities
               (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'issue', 'adoption-conflict-identity', '{}'::json, NOW(), NOW())
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
           (issue_id, external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, evidence_json)
         VALUES ($1, $2, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json)",
        &[&issue_ids[0], &conflicting],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, committed) = commit(
        &ctx,
        token,
        "adoption-commit-key",
        vec![first.clone(), id(issue_ids[1])],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    assert_eq!(
        committed["confirmed_issue_ids"],
        json!([issue_ids[1]]),
        "{committed}"
    );
    let refused = committed["refused_rows"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{committed}");
    assert_eq!(refused[0]["row_id"], first);
    assert_eq!(refused[0]["reason_code"], "row_not_approvable");
    assert_eq!(
        confirmed_external_id(&ctx.state, issue_ids[0])
            .await
            .as_deref(),
        Some("adoption-conflict-identity"),
        "the existing confirmed mapping is never erased"
    );
    clear_roster(volume);
}

use super::*;
use comicpile_roll_service::global_cbl::cutover::preflight;

#[tokio::test]
async fn personal_cutover_rehearses_three_mismatches_without_rewriting_the_library() {
    let (state, _guard) = setup().await;
    let reader = register(&state, "mode-cutover").await;
    let mut conn = state.pool.get().await.unwrap();
    assert!(preflight(&mut conn).await.unwrap().is_empty());
    // Synthetic equivalents of the three affected adoptions, retaining their
    // real IDs and counts. Black Hammer's authored #13 precedes #12.
    conn.batch_execute(&format!(
        r#"
        INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
        VALUES (1000185, {owner}, 'Green Lantern 05 - Geoff Johns Era', 'strict', NOW(), NOW()),
               (1000186, {owner}, 'Black Hammer', 'strict', NOW(), NOW()),
               (1000187, {owner}, 'Energon Universe', 'strict', NOW(), NOW());
        INSERT INTO global_cbl_definitions
            (id, definition_key, name, mode, authority_user_id, authority_custom_cbl_list_id)
        SELECT id - 1000016, 'fixture:' || id, name, 'loose', user_id, id
        FROM custom_cbl_lists WHERE user_id = {owner};
        INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at)
        SELECT id, authority_user_id, authority_custom_cbl_list_id, NOW()
        FROM global_cbl_definitions WHERE authority_user_id = {owner};
        INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        SELECT l.id, l.user_id, l.name, 'Comic', spec.n, l.id - 1000184, 'active', NOW(), spec.n
        FROM custom_cbl_lists l JOIN (VALUES (1000185,275), (1000186,106), (1000187,107)) spec(id,n)
        ON l.id = spec.id;
        INSERT INTO issues (id, thread_id, issue_number, position, status, read_at, created_at)
        SELECT (t.id - 1000000) * 1000 + n, t.id, n::text, n,
               CASE WHEN t.id = 1000186 AND n < 12 THEN 'read' ELSE 'unread' END,
               CASE WHEN t.id = 1000186 AND n < 12 THEN NOW() END, NOW()
        FROM threads t CROSS JOIN LATERAL generate_series(1,t.total_issues) n WHERE t.user_id = {owner};
        UPDATE threads SET issues_remaining = 95 WHERE id = 1000186;
        INSERT INTO custom_cbl_entries
            (list_id, issue_id, position, created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        SELECT thread_id, id, CASE id WHEN 186012 THEN 13 WHEN 186013 THEN 12 ELSE position END,
               NOW(), false, '[]'::json, 'none', id = 185275
        FROM issues WHERE thread_id IN (1000185,1000186,1000187);
        "#,
        owner = reader.id
    ))
    .await
    .unwrap();
    let evidence = r#"SELECT jsonb_build_array(
        (SELECT jsonb_agg(to_jsonb(l) ORDER BY id) FROM custom_cbl_lists l),
        (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM custom_cbl_entries e),
        (SELECT jsonb_agg(to_jsonb(a) ORDER BY id) FROM global_cbl_definition_adoptions a),
        (SELECT jsonb_agg(to_jsonb(d) ORDER BY id) FROM global_cbl_definitions d),
        (SELECT jsonb_agg(to_jsonb(t) ORDER BY id) FROM threads t),
        (SELECT jsonb_agg(to_jsonb(i) ORDER BY id) FROM issues i)
    )::text"#;
    let before: String = conn.query_one(evidence, &[]).await.unwrap().get(0);
    let checks = preflight(&mut conn).await.unwrap();
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].user_id, reader.id);
    assert!(checks[0].valid, "{checks:?}");
    let differences: Vec<_> = checks[0]
        .differences
        .iter()
        .map(|diff| {
            assert_eq!(diff.personal, "strict");
            assert_eq!(diff.template, "loose");
            (diff.list_id, diff.definition_id)
        })
        .collect();
    assert_eq!(
        differences,
        [(1000185, 169), (1000186, 170), (1000187, 171)]
    );
    let after: String = conn.query_one(evidence, &[]).await.unwrap().get(0);
    assert_eq!(before, after);

    let (status, roll) = authed(
        &state,
        "GET",
        "/api/v2/roll/eligible-issue-ids",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    let ids = roll["issue_ids"].as_array().unwrap();
    assert!(ids.contains(&json!(186013)), "{roll}");
    assert!(!ids.contains(&json!(186012)), "{roll}");

    // The list reader and the reading-boundary projection consume the same
    // personal-mode snapshot as Roll. Black Hammer's personal order is strict
    // (#13 before #12) while its shared definition stays loose, so both must
    // report #13 as the frontier and never promote #12 from the template.
    let (status, reader_view) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/1000186/reader",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader_view}");
    assert_eq!(reader_view["mode"], "strict");
    let entries = reader_view["entries"].as_array().unwrap();
    let entry = |issue_id: i64| {
        entries
            .iter()
            .find(|entry| entry["issue_id"] == json!(issue_id))
            .unwrap()
    };
    assert_eq!(entry(186013)["availability"], "available");
    assert_eq!(entry(186012)["availability"], "later");

    let (status, boundary) = authed(
        &state,
        "POST",
        "/api/v2/reading-boundaries",
        &reader,
        Some(json!({"thread_ids": [1000186]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{boundary}");
    let projected = &boundary["threads"]["1000186"];
    assert_eq!(projected["state"], "available");
    assert_eq!(projected["next"]["issue"]["issue_id"], json!(186013));
    assert_eq!(
        projected["next"]["issue"]["reading_lists"][0]["mode"],
        "strict"
    );

    // Queue derives its eligible set from the same evaluator as Roll and the
    // boundary projection, so the fixture thread stays queued and readable.
    let (status, queue_entry) = authed(
        &state,
        "GET",
        "/api/v2/queue-entries/1000186",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{queue_entry}");
    assert_eq!(queue_entry["thread_id"], json!(1000186));
    assert!(
        queue_entry["position"].as_i64().unwrap_or_default() >= 1,
        "{queue_entry}"
    );

    // Unlike inferred numbering, an explicit opposing prerequisite blocks
    // this cutover. The report cannot repair, delete or weaken that constraint.
    conn.batch_execute(
        "INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at)
                        VALUES (186012, 186013, 'reader', NOW())",
    )
    .await
    .unwrap();
    let rejected = preflight(&mut conn).await.unwrap();
    assert_eq!(rejected.len(), 1);
    assert!(!rejected[0].valid);
    assert_eq!(rejected[0].differences, checks[0].differences);
}

async fn set_mode(state: &Arc<AppState>, user: &Reader, path: &str, mode: &str) -> Value {
    let (status, list) = authed(state, "GET", path, user, None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let ids: Vec<_> = list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["issue_id"])
        .collect();
    let mut payload = json!({
        "name": list["name"], "description": list["description"],
        "expected_updated_at": list["updated_at"], "mode": mode, "issue_ids": ids,
    });
    let (mut status, mut result) = authed(state, "PUT", path, user, Some(payload.clone())).await;
    if status == StatusCode::CONFLICT {
        assert_eq!(
            result["detail"]["code"], "reading_list_predecessor_confirmation_required",
            "{result}"
        );
        payload["confirmed_predecessor_changes"] = result["detail"]["predecessor_changes"].clone();
        (status, result) = authed(state, "PUT", path, user, Some(payload)).await;
    }
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["mode"], mode);
    for field in [
        "list_version",
        "source_revision_sha",
        "source_content_hash",
        "selections",
        "overlap_decisions",
    ] {
        assert_eq!(result[field], list[field], "PUT changed {field}");
    }
    result
}

async fn roll_offers(state: &Arc<AppState>, reader: &Reader, issue_id: i32) -> bool {
    let (status, roll) = authed(
        state,
        "GET",
        "/api/v2/roll/eligible-issue-ids",
        reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    let eligible = roll["issue_ids"].as_array().unwrap();
    eligible.contains(&json!(issue_id))
}

#[tokio::test]
async fn concurrent_template_metadata_and_reader_edits_leave_both_personal_modes_independent() {
    let (state, _guard) = setup().await;
    let owner = register(&state, "mode-owner").await;
    let adopter = register(&state, "mode-adopter").await;
    let other = register(&state, "mode-other").await;
    seed_world(&state, owner.id, adopter.id, other.id).await;
    // Each reader's third issue is an independent series frontier in loose mode.
    // Otherwise natural series ordering would mask a leaked strict list mode.
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position,
                              status, total_issues, created_at)
         SELECT id + 3, user_id, 'Independent series', 'Comic', 1, 44, 'active', 1, NOW()
         FROM threads WHERE id IN (6101, 6102);
         UPDATE issues SET thread_id = thread_id + 3, position = 1 WHERE id IN (7103, 7203);
         UPDATE threads SET total_issues = 2, issues_remaining = CASE id WHEN 6101 THEN 2 ELSE 1 END
         WHERE id IN (6101, 6102);",
    )
    .await
    .unwrap();
    drop(conn);
    let template = format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}");
    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("{template}/adoptions"),
        &adopter,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let path = format!("/api/v2/reading-lists/{}", adopted["custom_cbl_list_id"]);
    let (status, detail) = authed(&state, "GET", &template, &owner, None).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let edit =
        json!({"expected_revision": detail["revision"], "description": "Updated template note"});
    let ((status, edited), saved) = tokio::join!(
        authed(&state, "PATCH", &template, &owner, Some(edit)),
        set_mode(&state, &adopter, &path, "strict"),
    );
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["propagated_adoption_count"], 0);
    assert_eq!(saved["source_revision_sha"], "rev-global");
    assert_eq!(edited["definition"]["mode"], "loose");
    let owner_path = "/api/v2/reading-lists/9501";
    for (reader, url, expected) in [
        (&adopter, path.as_str(), "strict"),
        (&owner, owner_path, "loose"),
    ] {
        let (status, view) = authed(&state, "GET", &format!("{url}/reader"), reader, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["mode"], expected, "{view}");
    }
    assert!(roll_offers(&state, &owner, 7103).await);
    assert!(!roll_offers(&state, &adopter, 7203).await);
    set_mode(&state, &owner, owner_path, "strict").await;
    let (status, unchanged) = authed(&state, "GET", &path, &adopter, None).await;
    assert_eq!(status, StatusCode::OK, "{unchanged}");
    assert_eq!(unchanged["updated_at"], saved["updated_at"]);
    assert_eq!(unchanged["entries"], saved["entries"]);
    set_mode(&state, &adopter, &path, "loose").await;
    let (status, independent) = authed(&state, "GET", owner_path, &owner, None).await;
    assert_eq!(status, StatusCode::OK, "{independent}");
    assert_eq!(independent["mode"], "strict");
    assert!(!roll_offers(&state, &owner, 7103).await);
    assert!(roll_offers(&state, &adopter, 7203).await);

    // The inverse direction: making the shared template strict never promotes
    // either reader's persisted loose mode to strict execution.
    set_mode(&state, &owner, owner_path, "loose").await;
    let (status, detail) = authed(&state, "GET", &template, &owner, None).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let (status, strict) = authed(
        &state,
        "PATCH",
        &template,
        &owner,
        Some(json!({"expected_revision": detail["revision"], "mode": "strict"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{strict}");
    assert_eq!(strict["definition"]["mode"], "strict");
    assert_eq!(strict["propagated_adoption_count"], 0);
    for (reader, url) in [(&owner, owner_path), (&adopter, path.as_str())] {
        let (status, view) = authed(&state, "GET", &format!("{url}/reader"), reader, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["mode"], "loose", "{view}");
    }
    assert!(roll_offers(&state, &owner, 7103).await);
    assert!(roll_offers(&state, &adopter, 7203).await);
}

#[tokio::test]
async fn personal_cutover_accepts_list_1000190_strict_with_loose_definition() {
    // Issue #7231: list 1000190 is personally strict while its linked
    // definition 174 is loose. That is a valid isolation case, not a
    // defect: the personal row stays authoritative in the preflight, the
    // reader projection and the boundary, and the library is not rewritten.
    let (state, _guard) = setup().await;
    let reader = register(&state, "mode-cutover-1000190").await;
    let mut conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
        VALUES (1000190, {owner}, 'Isolation list 1000190', 'strict', NOW(), NOW());
        INSERT INTO global_cbl_definitions
            (id, definition_key, name, mode, authority_user_id, authority_custom_cbl_list_id)
        VALUES (174, 'fixture:174', 'Isolation source', 'loose', {owner}, 1000190);
        INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at)
        VALUES (174, {owner}, 1000190, NOW());
        INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (1000190, {owner}, 'Isolation thread', 'Comic', 1, 1, 'active', NOW(), 2);
        INSERT INTO issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES (190001, 1000190, '1', 1, 'unread', NULL, NOW()),
               (190002, 1000190, '2', 2, 'unread', NULL, NOW());
        INSERT INTO custom_cbl_entries
            (list_id, issue_id, position, created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES (1000190, 190001, 0, NOW(), false, '[]'::json, 'none', false),
               (1000190, 190002, 1, NOW(), false, '[]'::json, 'none', false);
        "#,
        owner = reader.id
    ))
    .await
    .unwrap();
    // The library is untouched: the list stays strict and the definition stays loose.
    let row = conn
        .query_one(
            "SELECT (SELECT mode FROM custom_cbl_lists WHERE id = 1000190) AS list_mode, \
                    (SELECT mode FROM global_cbl_definitions WHERE id = 174) AS definition_mode",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "strict");
    assert_eq!(row.get::<_, String>(1), "loose");

    let checks = preflight(&mut conn).await.unwrap();
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert!(checks[0].valid, "{checks:?}");
    let differences: Vec<_> = checks[0]
        .differences
        .iter()
        .map(|diff| {
            assert_eq!(diff.personal, "strict");
            assert_eq!(diff.template, "loose");
            (diff.list_id, diff.definition_id)
        })
        .collect();
    assert_eq!(differences, vec![(1000190, 174)]);

    // The reader projection consumes the personal mode, not the template's.
    let (status, reader_view) = authed(
        &state,
        "GET",
        "/api/v2/reading-lists/1000190/reader",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader_view}");
    assert_eq!(reader_view["mode"], "strict");
    let entries = reader_view["entries"].as_array().unwrap();
    assert_eq!(entries[0]["issue_id"], json!(190001));
    assert_eq!(entries[0]["availability"], "available");
    assert_eq!(entries[1]["issue_id"], json!(190002));
    assert_eq!(entries[1]["availability"], "later");

    // The boundary projection names the same strict list mode.
    let (status, boundary) = authed(
        &state,
        "POST",
        "/api/v2/reading-boundaries",
        &reader,
        Some(json!({"thread_ids": [1000190]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{boundary}");
    let projected = &boundary["threads"]["1000190"];
    assert_eq!(
        projected["next"]["issue"]["reading_lists"][0]["mode"],
        "strict"
    );

    // The strict authored order gates the second entry: only the first
    // issue is Roll-eligible for this thread.
    let (status, roll) = authed(
        &state,
        "GET",
        "/api/v2/roll/eligible-issue-ids",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    let ids = roll["issue_ids"].as_array().unwrap();
    assert!(ids.contains(&json!(190001)), "{roll}");
    assert!(!ids.contains(&json!(190002)), "{roll}");
}

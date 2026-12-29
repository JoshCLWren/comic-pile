use super::*;

#[test]
fn legacy_theme_fields_are_ignored_without_restoring_a_preference() {
    let request: UserPreferencesPatchRequest = serde_json::from_value(serde_json::json!({
        "theme": "command-center"
    }))
    .expect("legacy unknown fields are ignored");
    let serialized = serde_json::to_value(request).expect("serializable request");
    assert_eq!(serialized, serde_json::json!({}));
}

#[test]
fn handler_registration_is_the_preferences_contract() {
    let document =
        serde_json::to_value(contract_routes().into_openapi()).expect("preferences OpenAPI");
    let path = &document["paths"]["/api/v2/users/me/preferences"];
    let methods: Vec<&str> = path
        .as_object()
        .expect("preferences path item")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(methods, ["get", "patch"]);
    for (method, statuses) in [
        ("get", &["200", "401", "503"][..]),
        ("patch", &["200", "400", "401", "415", "422", "503"][..]),
    ] {
        let operation = &path[method];
        assert_eq!(
            operation["operationId"],
            format!("{method}_user_preferences")
        );
        assert_eq!(operation["tags"], serde_json::json!(["users"]));
        assert_eq!(
            operation["security"],
            serde_json::json!([{"HTTPBearer": []}])
        );
        let documented: Vec<&str> = operation["responses"]
            .as_object()
            .expect("responses")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(documented, statuses, "{method} statuses");
        assert_eq!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/UserPreferencesResponse"
        );
        assert_eq!(
            operation["responses"]["401"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ErrorBody"
        );
    }
    assert_eq!(
        path["patch"]["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/UserPreferencesPatchRequest"
    );
    assert_eq!(
        document["components"]["schemas"]["UserPreferencesResponse"]["required"],
        serde_json::json!(["user_id"]),
        "user_id stays the only required response field"
    );
}

async fn db_fixture() -> (
    std::sync::Arc<AppState>,
    tokio_postgres::Client,
    tokio::sync::MutexGuard<'static, ()>,
) {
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
        .batch_execute("INSERT INTO users (id, username) VALUES (1, 'reader-1')")
        .await
        .expect("seed reader");
    (state, client, guard)
}

#[tokio::test]
async fn unset_preference_reads_strict_without_creating_a_row() {
    let (state, client, _db) = db_fixture().await;
    let Json(read) = get_user_preferences(State(state), AuthenticatedUser::for_test(1))
        .await
        .expect("preferences read must succeed");
    assert_eq!(read.user_id, 1);
    assert_eq!(read.default_reading_list_mode, "strict");
    // #7229: an unset preference stays unset. Reading must not materialise
    // an account default for a reader who never chose one.
    let rows = client
        .query_one("SELECT COUNT(*) FROM user_preferences WHERE user_id=1", &[])
        .await
        .expect("preference row count");
    assert_eq!(rows.get::<_, i64>(0), 0);
}

#[tokio::test]
async fn patch_persists_the_preferred_default_and_never_writes_the_theme() {
    let (state, client, _db) = db_fixture().await;
    client
        .execute(
            "INSERT INTO user_preferences (user_id, theme, created_at, updated_at) \
             VALUES (1, 'ink-gold', NOW(), NOW())",
            &[],
        )
        .await
        .expect("seed legacy preference");

    let bad = patch_user_preferences(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Json(UserPreferencesPatchRequest {
            default_reading_list_mode: Some("nonsense".to_string()),
            ..Default::default()
        }),
    )
    .await;
    assert!(
        matches!(bad, Err(ApiError::BadRequest(_))),
        "invalid mode must be refused: {bad:?}"
    );

    let Json(patched) = patch_user_preferences(
        State(state.clone()),
        AuthenticatedUser::for_test(1),
        Json(UserPreferencesPatchRequest {
            default_reading_list_mode: Some("loose".to_string()),
            ..Default::default()
        }),
    )
    .await
    .expect("valid patch must succeed");
    assert_eq!(patched.default_reading_list_mode, "loose");

    let Json(read) = get_user_preferences(State(state), AuthenticatedUser::for_test(1))
        .await
        .expect("preferences read must succeed");
    assert_eq!(read.default_reading_list_mode, "loose");

    let row = client
        .query_one(
            "SELECT theme, default_reading_list_mode FROM user_preferences WHERE user_id=1",
            &[],
        )
        .await
        .expect("preference row");
    assert_eq!(
        row.get::<_, String>(0),
        "ink-gold",
        "legacy theme untouched"
    );
    assert_eq!(
        row.get::<_, Option<String>>(1).as_deref(),
        Some("loose"),
        "chosen preference persists"
    );
    // No row is created for a reader who never patched (#7229 scope).
    let rows = client
        .query_one("SELECT COUNT(*) FROM user_preferences WHERE user_id=2", &[])
        .await
        .expect("missing preference count");
    assert_eq!(rows.get::<_, i64>(0), 0);
}

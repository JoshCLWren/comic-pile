//! Explicit-refresh budget and hydration failure-class outcomes (#8021,
//! #5840): what the reader is told when ComicVine is slow or refuses.

use super::*;

/// #8021: a provider that answers after 5 seconds fills the comic on an
/// explicit refresh (its own budget), while the save path's 3 second
/// inline cap still returns a timeout instead of waiting.
#[tokio::test]
async fn explicit_refresh_waits_past_five_seconds_but_save_cap_holds() {
    let Some(state) = crate::test_support::test_state(2).await else {
        return;
    };
    let _guard = crate::test_support::reset_for_test(&state).await;
    let identity_id = seed_confirmed_identity(&state, "4000-29319", &json!({})).await;
    let body = json!({
        "status_code": 1,
        "results": deep_provider_result(29319, "2026-11-01 17:33:53"),
    })
    .to_string();
    let fake = state.recording_fake().expect("recording provider");
    fake.push_delayed_ok(
        Duration::from_millis(5200),
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(body.clone()),
    );
    let started = Instant::now();
    let refreshed = hydrate_confirmed_identity_inline(
        &state,
        1,
        1,
        crate::catalog_commit::explicit_refresh_budget(Duration::ZERO),
        "TESTKEY123",
        true,
    )
    .await;
    assert_eq!(
        refreshed,
        MetadataHydration::of(MetadataHydrationOutcome::Complete),
        "explicit refresh must wait for a slow-but-answering provider"
    );
    assert!(started.elapsed() >= Duration::from_secs(5));
    assert_eq!(
        read_metadata(&state, identity_id).await["creator_credits"][0]["name"],
        "Writer"
    );

    fake.push_delayed_ok(
        Duration::from_millis(5200),
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(body),
    );
    let started = Instant::now();
    let saved = hydrate_confirmed_identity_inline(
        &state,
        1,
        1,
        crate::catalog_commit::inline_hydration_budget(Duration::ZERO),
        "TESTKEY123",
        true,
    )
    .await;
    assert_eq!(
        saved,
        MetadataHydration::of(MetadataHydrationOutcome::Timeout),
        "the save path keeps its 3 second cap"
    );
    assert!(
        started.elapsed() < Duration::from_millis(4500),
        "save returned within its cap, took {:?}",
        started.elapsed()
    );
    assert_eq!(fake.calls().len(), 2, "one provider call per attempt");
}

/// #5840: every failure class returns its own bounded, truthful outcome,
/// keeps the confirmed mapping, and never writes or erases stored metadata.
#[tokio::test]
async fn inline_hydration_failure_classes_are_distinct_and_preserve_state() {
    let stored = json!({"creator_credits": [{"id": 9, "name": "Kept", "role": "writer"}]});
    let budget = Duration::from_secs(5);
    let cases: Vec<(&str, MetadataHydration)> = vec![
        (
            "throttle",
            MetadataHydration {
                outcome: MetadataHydrationOutcome::RateLimited,
                retry_after_seconds: Some(120),
                provider_status: Some(429),
                refused: false,
            },
        ),
        (
            "forbidden",
            MetadataHydration {
                outcome: MetadataHydrationOutcome::ProviderUnavailable,
                retry_after_seconds: None,
                provider_status: Some(403),
                refused: false,
            },
        ),
        (
            "transport",
            MetadataHydration::of(MetadataHydrationOutcome::ProviderUnavailable),
        ),
        (
            "bad_envelope",
            MetadataHydration::of(MetadataHydrationOutcome::ProviderUnavailable),
        ),
        (
            "wrong_identity",
            MetadataHydration::of(MetadataHydrationOutcome::InvalidResponse),
        ),
        (
            "missing_results",
            MetadataHydration::of(MetadataHydrationOutcome::InvalidResponse),
        ),
    ];
    for (case, expected) in cases {
        let Some(state) = crate::test_support::test_state(2).await else {
            return;
        };
        let _guard = crate::test_support::reset_for_test(&state).await;
        let identity_id = seed_confirmed_identity(&state, "4000-29319", &stored).await;
        let fake = state.recording_fake().expect("recording provider");
        match case {
            "throttle" => {
                let mut headers = HeaderMap::new();
                headers.insert("retry-after", "120".parse().unwrap());
                fake.push_ok(StatusCode::TOO_MANY_REQUESTS, headers, Bytes::new());
            }
            "forbidden" => fake.push_ok(StatusCode::FORBIDDEN, HeaderMap::new(), Bytes::new()),
            "transport" => fake.push_error(crate::outbound::OutboundError::Connect(
                "refused".to_owned(),
            )),
            "bad_envelope" => fake.push_ok(
                StatusCode::OK,
                HeaderMap::new(),
                Bytes::from(json!({"status_code": 100, "error": "Invalid API Key"}).to_string()),
            ),
            "wrong_identity" => fake.push_ok(
                StatusCode::OK,
                HeaderMap::new(),
                Bytes::from(
                    json!({"status_code": 1, "results": deep_provider_result(777, "2026-11-01 17:33:53")})
                        .to_string(),
                ),
            ),
            _ => fake.push_ok(
                StatusCode::OK,
                HeaderMap::new(),
                Bytes::from(json!({"status_code": 1}).to_string()),
            ),
        }
        let result =
            hydrate_confirmed_identity_inline(&state, 1, 1, budget, "TESTKEY123", true).await;
        assert_eq!(result, expected, "{case}");
        assert!(!result.is_terminal_success(), "{case}");
        assert_eq!(confirmed_count(&state).await, 1, "{case}: mapping kept");
        assert_eq!(
            read_metadata(&state, identity_id).await,
            stored,
            "{case}: valid stored metadata is never overwritten by a failure"
        );
    }
}

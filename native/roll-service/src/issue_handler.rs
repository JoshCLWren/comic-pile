//! Native, authenticated PATCH /api/v2/issues/{issue_id}.
//! Manual completion validates ownership, not Reading List eligibility.
use crate::{
    auth::AuthenticatedUser,
    db,
    dice_api::Pending,
    issue_service::{
        self, IssueCardsRequest, IssueCardsResponse, IssueReadRateRequest, IssueReadRateResponse,
    },
    ApiError, AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde_json::Value;
use std::sync::Arc;
use tokio_postgres::IsolationLevel;

/// Mirror Python extract_cover_source: trim strings and skip absent, null,
/// non-string and empty values before falling back through stored image sizes.
/// URL validation remains separate, so an invalid nonempty source does not
/// silently select different artwork from a lower-priority field.
pub(crate) fn extract_cover_source(metadata: &Value) -> Option<&str> {
    fn nonempty(value: &Value) -> Option<&str> {
        value.as_str().map(str::trim).filter(|s| !s.is_empty())
    }
    let image_keys = [
        "original_url",
        "super_url",
        "screen_large_url",
        "medium_url",
        "screen_url",
        "small_url",
        "thumb_url",
        "tiny_url",
        "icon_url",
    ];
    ["image_url", "primary_image"]
        .iter()
        .filter_map(|key| metadata.get(key))
        .find_map(nonempty)
        .or_else(|| {
            let image = metadata.get("image")?;
            image_keys
                .iter()
                .filter_map(|key| image.get(key))
                .find_map(nonempty)
        })
        .or_else(|| {
            let raw = metadata.get("raw_provider_payload")?;
            let raw_image = raw.get("image");
            raw_image
                .and_then(|image| {
                    image_keys
                        .iter()
                        .filter_map(|key| image.get(key))
                        .find_map(nonempty)
                })
                .or_else(|| {
                    ["image_url", "primary_image"]
                        .iter()
                        .filter_map(|key| raw.get(key))
                        .find_map(nonempty)
                })
        })
}

/// Commit status, rating, history and frontier atomically.
pub async fn read_rate_issue(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(issue_id): Path<i32>,
    Json(request): Json<IssueReadRateRequest>,
) -> Result<Json<IssueReadRateResponse>, ApiError> {
    issue_service::validate(&request)?;
    let mut pending = Pending::new(db::checkout(&state).await?);
    let result = {
        let tx = pending
            .connection()
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()
            .await
            .map_err(db::query_error)?;
        let receipt = issue_service::persist(&tx, user, issue_id, &request).await?;
        tx.commit().await.map_err(db::query_error)?;
        receipt
    };
    pending.release();
    Ok(Json(result))
}

/// Return one bounded owner-scoped card projection for the visible issue group.
pub async fn issue_cards(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<IssueCardsRequest>,
) -> Result<Json<IssueCardsResponse>, ApiError> {
    issue_service::validate_cards(&request)?;
    let connection = db::checkout(&state).await?;
    Ok(Json(
        issue_service::cards(&connection, user, &request.issue_ids).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, router};
    use serde_json::json;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn issue_patch_checks_authentication_without_database_config_access() {
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let app = router(Arc::new(AppState::new(config).unwrap()));
        let response = app
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/api/v2/issues/42")
                    .header("content-type", "application/json")
                    .header("cookie", "csrf_token=synthetic-test-csrf")
                    .header("x-csrf-token", "synthetic-test-csrf")
                    .body(Body::from(
                        r#"{"status":"read","idempotency_key":"test-issue-012345"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn stored_image_sizes_follow_python_fallback_order() {
        for key in ["original_url", "super_url", "medium_url", "small_url"] {
            let mut metadata = json!({"image": {}});
            metadata["image"][key] = json!(" https://example.com/cover.jpg ");
            assert_eq!(
                extract_cover_source(&metadata),
                Some("https://example.com/cover.jpg")
            );
        }
        let metadata = json!({"image": {
            "original_url": null, "super_url": " ",
            "medium_url": "https://example.com/medium.jpg",
            "small_url": "https://example.com/small.jpg"
        }});
        assert_eq!(
            extract_cover_source(&metadata),
            Some("https://example.com/medium.jpg")
        );
    }

    #[test]
    fn empty_and_non_string_direct_fields_do_not_hide_stored_covers() {
        for value in [json!(null), json!(""), json!("  "), json!(23), json!({})] {
            let metadata = json!({"image_url": value, "primary_image": " https://example.com/primary.jpg ",
                                  "image": {"original_url": "https://example.com/nested.jpg"}});
            assert_eq!(
                extract_cover_source(&metadata),
                Some("https://example.com/primary.jpg")
            );
        }
        assert_eq!(
            extract_cover_source(&json!({"image_url": null, "primary_image": " ",
            "image": {"super_url": "https://example.com/super.jpg"}})),
            Some("https://example.com/super.jpg")
        );
        for metadata in [
            json!(null),
            json!({}),
            json!({"image": "bad"}),
            json!({"image": {"original_url": false}}),
        ] {
            assert_eq!(extract_cover_source(&metadata), None);
        }
    }

    #[test]
    fn first_nonempty_source_wins_even_before_url_validation() {
        let metadata = json!({"image_url": " invalid-source ",
            "primary_image": "https://example.com/primary.jpg",
            "image": {"original_url": "https://example.com/original.jpg"}});
        assert_eq!(extract_cover_source(&metadata), Some("invalid-source"));
        let metadata = json!({"image_url": " https://example.com/direct.jpg ",
            "primary_image": "https://example.com/primary.jpg"});
        assert_eq!(
            extract_cover_source(&metadata),
            Some("https://example.com/direct.jpg")
        );
    }
}

use crate::{comicvine_v2, reading_plan_sync};
use axum::http::Uri;
use std::time::Duration;

/// Budget for one related comic discovery read.
///
/// The read projects story-arc, character, team and creator relationships in
/// one query. The browser allows 60 s (`COMICVINE_RELATED_TIMEOUT_MS`); the
/// server keeps a margin so it can answer before the client cancels, while a
/// slow but legitimate read no longer becomes a 503 first (#6194, #6332).
pub(super) const RELATED_DISCOVERY_DEADLINE: Duration = Duration::from_secs(55);

/// Per-route request deadlines used by `bound_request`. Cron drains run longer
/// than ordinary requests. The release-sync deadline is derived from the
/// handler's own wall-clock budget (`CRON_MAX_DURATION`) with a margin so the
/// budget-exhaustion branch can actually return its truncated report (with the
/// deferred counts) instead of an opaque 503.
pub(super) fn request_timeout_for(path: &str, default_timeout: Duration) -> Duration {
    match path {
        // The manual run uses the same handler budget as the cron, so it
        // stops itself at its deadline and answers instead of a 503 (#7405).
        "/api/v2/cron/release-sync" | "/api/v2/releases/sync/runs" => {
            reading_plan_sync::CRON_MAX_DURATION + Duration::from_secs(10)
        }
        // Series import fetches the volume and its full roster, then adopts
        // every issue in one transaction; the browser allows 120 s
        // (`SERIES_IMPORT_TIMEOUT_MS`), so the server must too (#4631578684).
        "/api/v2/comicvine/series:import" => comicvine_v2::SERIES_IMPORT_REQUEST_DEADLINE,
        // Volume rosters page through ComicVine before answering (#4835).
        path if comicvine_v2::needs_roster_deadline(path) => comicvine_v2::ROSTER_REQUEST_DEADLINE,
        _ => default_timeout,
    }
}

/// Effective request deadline for one inbound URI.
///
/// Related discovery is opt-in (`include_related=true`) and materially more
/// expensive than the ordinary intelligence read, so it gets the browser's
/// budget instead of the shared default (#6194, #6332).
pub(super) fn request_timeout_for_uri(uri: &Uri, default_timeout: Duration) -> Duration {
    let timeout = request_timeout_for(uri.path(), default_timeout);
    if is_related_discovery(uri) {
        timeout.max(RELATED_DISCOVERY_DEADLINE)
    } else {
        timeout
    }
}

/// Whether this URI is the owner-scoped issue intelligence read with the
/// explicit related-discovery projection.
fn is_related_discovery(uri: &Uri) -> bool {
    let Some(rest) = uri.path().strip_prefix("/api/v2/issues/") else {
        return false;
    };
    let Some(issue_id) = rest.strip_suffix("/comicvine") else {
        return false;
    };
    !issue_id.is_empty() && !issue_id.contains('/') && query_is_true(uri.query(), "include_related")
}

/// Exact `name=true` query flag, matching what the handler's serde bool
/// extractor accepts (anything else is rejected before the query runs).
fn query_is_true(query: Option<&str>, name: &str) -> bool {
    query.is_some_and(|query| {
        query.split('&').any(|pair| {
            pair.split_once('=')
                .is_some_and(|(key, value)| key == name && value == "true")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_release_sync_shares_the_cron_deadline() {
        let default = Duration::from_secs(3);
        assert_eq!(
            request_timeout_for("/api/v2/releases/sync/runs", default),
            request_timeout_for("/api/v2/cron/release-sync", default),
            "the manual run gets the same budget as the cron, not the default (#7405)"
        );
    }
    use crate::config::Config;
    use crate::AppState;
    use std::sync::Arc;

    fn uri(value: &str) -> Uri {
        value.parse().unwrap()
    }

    #[test]
    fn related_discovery_uses_the_browser_deadline() {
        let default = Duration::from_secs(10);
        for path in [
            "/api/v2/issues/2/comicvine?include_related=true",
            "/api/v2/issues/2/comicvine?foo=1&include_related=true",
        ] {
            assert_eq!(
                request_timeout_for_uri(&uri(path), default),
                RELATED_DISCOVERY_DEADLINE,
                "{path}"
            );
        }
        for path in [
            "/api/v2/issues/2/comicvine",
            "/api/v2/issues/2/comicvine?include_related=false",
            "/api/v2/issues/2/comicvine?not_include_related=true",
            "/api/v2/issues/2/comicvine/extra?include_related=true",
            "/api/v2/comicvine/issues/2?include_related=true",
        ] {
            assert_eq!(
                request_timeout_for_uri(&uri(path), default),
                default,
                "{path}"
            );
        }
        // The route deadline never shortens a longer configured budget.
        let longer = Duration::from_secs(90);
        assert_eq!(
            request_timeout_for_uri(
                &uri("/api/v2/issues/2/comicvine?include_related=true"),
                longer
            ),
            longer
        );
    }

    #[tokio::test]
    async fn database_budget_follows_the_effective_request_deadline() {
        let config = Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some("postgres://reader@localhost/comic_pile".to_string()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic".to_string()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("10000".to_string()),
            _ => None,
        })
        .unwrap();
        let state = Arc::new(AppState::new(config).unwrap());
        assert_eq!(crate::db::db_budget(&state), state.request_timeout);

        let deadline = std::time::Instant::now() + RELATED_DISCOVERY_DEADLINE;
        let budget = crate::REQUEST_DEADLINE
            .scope(deadline, async { crate::db::db_budget(&state) })
            .await;
        assert!(budget > Duration::from_secs(50), "{budget:?}");
        assert!(budget <= RELATED_DISCOVERY_DEADLINE, "{budget:?}");
    }
}

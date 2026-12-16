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

/// Server deadline for one CBL adoption commit (#7109).
///
/// The browser allows 60 s for `POST /api/v2/reading-lists/{id}/adoption-commits`
/// (`commitSource`/`commitNew` in `api-cbl-sources.ts` pass `timeout: 60_000`),
/// and one commit reconciles and materializes the whole source in a single
/// transaction — 234 entries for Green Lantern by Geoff Johns across 17
/// series. Under the shared 10 s default the ingress deadline cancelled that
/// transaction at 10,008 ms and rolled it back, so no receipt or source link
/// was ever stored. The server keeps the same 5 s margin under the browser
/// budget as related discovery, so a slow-but-legitimate commit can finish
/// (and store its receipt) before the client gives up.
pub(super) const ADOPTION_COMMIT_REQUEST_DEADLINE: Duration = Duration::from_secs(55);

/// True for the adoption-commit route (`POST .../reading-lists/{id}/adoption-commits`).
pub(super) fn is_adoption_commit_path(path: &str) -> bool {
    path.strip_prefix("/api/v2/reading-lists/")
        .and_then(|rest| rest.strip_suffix("/adoption-commits"))
        .is_some_and(|id| !id.is_empty() && !id.contains('/'))
}

/// Per-route request deadlines used by `bound_request`. Cron drains run longer
/// than ordinary requests. The release-sync deadline is derived from the
/// handler's own wall-clock budget (`CRON_MAX_DURATION`) with a margin so the
/// budget-exhaustion branch can actually return its truncated 200 report
/// (Python parity: `ScheduledSyncResponse{truncated: true}`) instead of a 503.
pub(super) fn request_timeout_for(path: &str, default_timeout: Duration) -> Duration {
    match path {
        "/api/v2/cron/release-sync" => {
            reading_plan_sync::CRON_MAX_DURATION + Duration::from_secs(10)
        }
        // Series import fetches the volume and its full roster, then adopts
        // every issue in one transaction; the browser allows 120 s
        // (`SERIES_IMPORT_TIMEOUT_MS`), so the server must too (#4631578684).
        "/api/v2/comicvine/series:import" => comicvine_v2::SERIES_IMPORT_REQUEST_DEADLINE,
        // Volume rosters page through ComicVine before answering (#4835).
        path if comicvine_v2::needs_roster_deadline(path) => comicvine_v2::ROSTER_REQUEST_DEADLINE,
        // One transaction adopts the whole source (#7109); the browser allows
        // 60 s, so the shared default must not cancel it at 10 s.
        path if is_adoption_commit_path(path) => {
            ADOPTION_COMMIT_REQUEST_DEADLINE.max(default_timeout)
        }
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

    #[test]
    fn adoption_commit_uses_the_browser_derived_deadline() {
        // #7109: the reported failure was a 503 at 10,008 ms — the shared
        // default cancelled the adoption transaction before it could commit.
        let default = Duration::from_secs(10);
        for path in [
            "/api/v2/reading-lists/231/adoption-commits",
            "/api/v2/reading-lists/1/adoption-commits",
        ] {
            assert_eq!(
                request_timeout_for(path, default),
                ADOPTION_COMMIT_REQUEST_DEADLINE,
                "{path}"
            );
            assert_eq!(
                request_timeout_for_uri(&uri(path), default),
                ADOPTION_COMMIT_REQUEST_DEADLINE,
                "{path}"
            );
        }
        // The route deadline never shortens a longer configured budget.
        let longer = Duration::from_secs(90);
        assert_eq!(
            request_timeout_for("/api/v2/reading-lists/231/adoption-commits", longer),
            longer
        );
        // Near-miss paths keep the shared default.
        for path in [
            "/api/v2/reading-lists/231/adoption-commits/extra",
            "/api/v2/reading-lists//adoption-commits",
            "/api/v2/reading-lists/231",
            "/api/v1/reading-lists/231/adoption-commits",
            "/api/v2/reading-lists/231/adoption-previews",
        ] {
            assert_eq!(request_timeout_for(path, default), default, "{path}");
            assert!(!is_adoption_commit_path(path), "{path}");
        }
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

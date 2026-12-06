use crate::{comicvine_v2, reading_plan_sync};
use std::time::Duration;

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
        _ => default_timeout,
    }
}

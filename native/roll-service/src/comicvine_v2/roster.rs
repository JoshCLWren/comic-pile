//! Volume issue roster reads from the provider. Split from `comicvine_v2.rs` (#7428).

use super::*;

// ---------------------------------------------------------------------------
// Volume issue roster (Python `ComicVineClient.fetch_volume_issues`).
// ---------------------------------------------------------------------------

/// ComicVine `/issues` page size (Python `COLLECTION_PAGE_LIMIT`).
pub(super) const ROSTER_PAGE_SIZE: usize = 100;
/// Python `VOLUME_ISSUES_PAGE_CONCURRENCY`: remaining roster pages are fetched
/// at most this many at a time.
pub(super) const ROSTER_PAGE_CONCURRENCY: usize = 4;
/// Safety bound on roster pagination (100 rows/page, so 10,000 issues).
/// Python walks every page; Rust fails loudly past this bound rather than
/// returning a truncated roster as if it were complete.
pub(super) const MAX_ROSTER_PAGES: usize = 100;

/// One validated roster page (Python `VolumeIssuePage`).
#[derive(Debug)]
pub(super) struct RosterPage {
    pub(super) rows: Vec<Value>,
    pub(super) total: Option<usize>,
}

/// Python `volume.get("id") not in (None, volume_id)` with Python equality
/// (`5 == 5.0 == True`-style numeric comparison, strings never equal).
pub(super) fn belongs_to_volume(id: &Value, volume_id: i32) -> bool {
    match id {
        Value::Null => true,
        Value::Number(n) => n.as_f64() == Some(f64::from(volume_id)),
        Value::Bool(flag) => i32::from(*flag) == volume_id,
        _ => false,
    }
}

/// Validate one `/issues` page exactly like Python `_fetch_volume_issue_page`:
/// a page without a `results` list is a provider error, never an empty page
/// (#4635551195); non-object rows are dropped; a row whose `volume.id`
/// differs from the requested volume means the provider ignored the filter,
/// so the whole roster is refused.
pub(super) fn roster_page(payload: &Value, volume_id: i32) -> Result<RosterPage, ProviderFailure> {
    let results = payload
        .get("results")
        .and_then(Value::as_array)
        .ok_or(ProviderFailure::InvalidResponse)?;
    let rows: Vec<Value> = results
        .iter()
        .filter(|row| row.is_object())
        .cloned()
        .collect();
    let foreign_row = rows.iter().any(|row| {
        row.get("volume")
            .and_then(Value::as_object)
            .is_some_and(|volume| {
                !belongs_to_volume(volume.get("id").unwrap_or(&Value::Null), volume_id)
            })
    });
    if foreign_row {
        return Err(ProviderFailure::InvalidResponse);
    }
    // Python keeps the total only when it is an `int`.
    let total = match payload.get("number_of_total_results") {
        Some(Value::Number(n)) => n.as_i64().map(|total| total.max(0) as usize),
        Some(Value::Bool(flag)) => Some(usize::from(*flag)),
        _ => None,
    };
    Ok(RosterPage { rows, total })
}

pub(super) async fn fetch_roster_page(
    state: &AppState,
    volume_id: i32,
    key: &str,
    // not-pagination: page offset in ComicVine's roster API, not a local list.
    offset: usize,
    fresh: bool,
) -> Result<RosterPage, ProviderFailure> {
    let extra = format!(
        "&filter=volume:{volume_id}&limit={ROSTER_PAGE_SIZE}&offset={offset}\
         &field_list=id,issue_number,name,cover_date,store_date,image,site_detail_url,volume"
    );
    let payload = if fresh {
        state
            .comicvine_limits
            .call_fresh(&state.outbound, "issues", &extra, key)
            .await?
    } else {
        state
            .comicvine_limits
            .call(&state.outbound, "issues", &extra, key)
            .await?
    };
    roster_page(&payload, volume_id)
}

/// Fetch the complete, validated issue roster for one volume. The first page
/// is fetched alone; an omitted total walks forward until a short page; a
/// short or complete first page is the roster; otherwise the remaining fixed
/// offsets are fetched concurrently (at most [`ROSTER_PAGE_CONCURRENCY`] in
/// flight) and assembled in offset order (#4635551186). Any malformed page
/// fails the whole roster.
/// `fresh` is Python `fetch_volume_issues(refresh=True)` (series import).
pub(super) async fn provider_roster(
    state: &Arc<AppState>,
    volume_id: i32,
    key: &str,
    fresh: bool,
) -> Result<Vec<Value>, ProviderFailure> {
    let first = fetch_roster_page(state, volume_id, key, 0, fresh).await?;
    let Some(total) = first.total else {
        let mut rows = first.rows;
        let mut last_len = rows.len();
        let mut pages = 1usize;
        while last_len >= ROSTER_PAGE_SIZE {
            if pages >= MAX_ROSTER_PAGES {
                return Err(ProviderFailure::InvalidResponse);
            }
            let page = fetch_roster_page(state, volume_id, key, rows.len(), fresh).await?;
            pages += 1;
            last_len = page.rows.len();
            rows.extend(page.rows);
        }
        return Ok(rows);
    };
    if first.rows.len() >= total || first.rows.len() < ROSTER_PAGE_SIZE {
        return Ok(first.rows);
    }
    let pages_needed = total.div_ceil(ROSTER_PAGE_SIZE);
    if pages_needed > MAX_ROSTER_PAGES {
        return Err(ProviderFailure::InvalidResponse);
    }
    let offsets: Vec<usize> = (1..pages_needed)
        .map(|page| page * ROSTER_PAGE_SIZE)
        .collect();
    let mut pages: Vec<Option<Vec<Value>>> = vec![None; offsets.len()];
    // Dropping the set (error or request deadline) aborts in-flight fetches.
    let mut in_flight = tokio::task::JoinSet::new();
    let mut next = 0usize;
    loop {
        while next < offsets.len() && in_flight.len() < ROSTER_PAGE_CONCURRENCY {
            let (state, key, index, offset) =
                (Arc::clone(state), key.to_owned(), next, offsets[next]);
            in_flight.spawn(async move {
                (
                    index,
                    fetch_roster_page(&state, volume_id, &key, offset, fresh).await,
                )
            });
            next += 1;
        }
        let Some(joined) = in_flight.join_next().await else {
            break;
        };
        let (index, page) = joined.map_err(|_| ProviderFailure::InvalidResponse)?;
        pages[index] = Some(page?.rows);
    }
    let mut rows = first.rows;
    for page in pages {
        rows.extend(page.ok_or(ProviderFailure::InvalidResponse)?);
    }
    Ok(rows)
}

/// Python `ComicVineClient.fetch_volume` (`payload["results"]`).
pub(super) async fn provider_volume(
    state: &AppState,
    volume_id: i32,
    key: &str,
) -> Result<Value, ProviderFailure> {
    let payload = state
        .comicvine_limits
        .call(
            &state.outbound,
            &format!("volume/4050-{volume_id}"),
            "",
            key,
        )
        .await?;
    Ok(payload.get("results").cloned().unwrap_or(Value::Null))
}

/// Python `get_comicvine_series_issues`: each provider read degrades
/// independently (a roster failure is an empty roster; a volume failure or a
/// volume without a string name is the `Volume <id>` label).
pub(super) async fn series_issues_response(
    state: &Arc<AppState>,
    volume_id: i32,
    series_name: String,
    key: Option<&str>,
) -> ComicVineSeriesIssuesResponse {
    let fallback = || format!("Volume {volume_id}");
    let Some(key) = key else {
        return ComicVineSeriesIssuesResponse {
            comicvine_volume_id: volume_id,
            series_name: if series_name.is_empty() {
                fallback()
            } else {
                series_name
            },
            issues: Vec::new(),
        };
    };
    let (roster, series_name) = if series_name.is_empty() {
        // Python schedules the roster and the volume read together, so the
        // two provider round trips overlap.
        let (roster, volume) = tokio::join!(
            provider_roster(state, volume_id, key, false),
            provider_volume(state, volume_id, key)
        );
        let name = volume.ok().and_then(|volume| match volume {
            Value::Object(map) => Some(python_str(map.get("name")).unwrap_or_else(fallback)),
            _ => None,
        });
        (roster, name.unwrap_or_else(fallback))
    } else {
        (
            provider_roster(state, volume_id, key, false).await,
            series_name,
        )
    };
    let issues = match roster {
        Ok(rows) => rows.iter().filter_map(issue_candidate).collect(),
        Err(failure) => {
            tracing::warn!(volume_id, ?failure, "comicvine roster fetch failed");
            Vec::new()
        }
    };
    ComicVineSeriesIssuesResponse {
        comicvine_volume_id: volume_id,
        series_name,
        issues,
    }
}

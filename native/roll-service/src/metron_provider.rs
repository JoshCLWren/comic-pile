//! Minimal Metron provider client (#7404).
//!
//! Metron is the publication-status authority the ComicVine API lacks:
//! `GET /api/series/?cv_id=<ComicVine volume id>` resolves the same series,
//! `GET /api/series/{id}/` carries `status`, `year_end`, `issue_count`,
//! `modified` and `series_type`, and `GET /api/issue/?series_id=..&
//! store_date_range_after=..&store_date_range_before=..` lists solicited
//! issues with `store_date` and `foc_date`.
//!
//! Auth is `Authorization: Bearer $METRON_API_KEY`. The key is read here, never
//! logged, and an absent key is a normal "not configured" answer so the caller
//! can fall back to ComicVine release history. A 429 carries the provider's
//! `Retry-After` bound; no other response header or body text escapes.

use crate::{
    comicvine_limits::parse_retry_after,
    outbound::{OutboundHttp, OutboundRequest},
};
use bytes::Bytes;
use chrono::NaiveDate;
use http_body_util::BodyExt;
use serde_json::Value;
use std::{sync::Arc, time::Duration};

pub(crate) const HOST: &str = "metron.cloud";
const API_PREFIX: &str = "/api/";
const PROVIDER_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: usize = 2_000_000;

/// Bounded, secret-free failure vocabulary for every Metron boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MetronFailure {
    /// No usable `METRON_API_KEY` is configured.
    NotConfigured,
    /// Transport failure or a non-success HTTP status (status when known).
    Unavailable { status: Option<u16> },
    /// The provider asked for a bounded backoff before another call.
    RateLimited { retry_after_seconds: u32 },
    /// The bounded provider deadline elapsed.
    Timeout,
    /// The payload was missing, oversized, non-JSON or the wrong shape.
    InvalidResponse,
}

/// Trim a configured key and refuse control bytes so it can never become a
/// malformed header or a log-injected value. The value itself is never logged.
fn normalize_api_key(raw: &str) -> Option<String> {
    let key = raw.trim();
    if key.is_empty() || key.chars().any(char::is_control) {
        return None;
    }
    Some(key.to_owned())
}

/// The single `METRON_API_KEY` read. Absent, blank or malformed means the
/// caller runs the ComicVine-only fallback instead of treating it as an outage.
pub(crate) fn api_key() -> Option<String> {
    std::env::var("METRON_API_KEY")
        .ok()
        .and_then(|raw| normalize_api_key(&raw))
}

/// Provider rows are either a bare array or an object with a `results` array;
/// a detail answer may be the object itself. Accept all three without
/// inventing a wrapper the body does not guarantee.
fn result_rows(payload: &Value) -> Vec<&Value> {
    if let Some(rows) = payload.get("results").and_then(Value::as_array) {
        return rows.iter().collect();
    }
    if let Some(rows) = payload.as_array() {
        return rows.iter().collect();
    }
    vec![payload]
}

fn positive_id(value: &Value) -> Option<i64> {
    let raw = value.get("id")?;
    raw.as_i64()
        .or_else(|| raw.as_str().and_then(|text| text.trim().parse().ok()))
        .filter(|id| *id > 0)
}

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn integer(value: Option<&Value>) -> Option<i32> {
    let raw = value?;
    let parsed = raw
        .as_i64()
        .or_else(|| raw.as_str().and_then(|text| text.trim().parse().ok()))?;
    i32::try_from(parsed).ok()
}

/// Parse a provider day. Metron date fields are `YYYY-MM-DD`; a datetime is
/// truncated to its day rather than rejected, matching the release-sync
/// parser's tolerance for ComicVine timestamps.
pub(crate) fn provider_day(value: Option<&Value>) -> Option<String> {
    let raw = text(value)?;
    let day = raw.get(..10)?;
    NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .ok()
        .map(|_| day.to_owned())
}

/// One Metron series identity with the publication fields the issue tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MetronSeries {
    pub id: i64,
    pub status: Option<String>,
    pub year_end: Option<i32>,
    pub issue_count: Option<i32>,
    pub modified: Option<String>,
    pub series_type: Option<String>,
}

impl MetronSeries {
    fn from_value(value: &Value) -> Option<Self> {
        Some(Self {
            id: positive_id(value)?,
            status: text(value.get("status")),
            year_end: integer(value.get("year_end")),
            issue_count: integer(value.get("issue_count")),
            modified: text(value.get("modified")),
            series_type: text(value.get("series_type")),
        })
    }
}

/// One solicited Metron issue. `number` is read from `number` (the provider's
/// issue label) with `issue_number` accepted as the alternative spelling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MetronIssue {
    pub number: String,
    pub store_date: Option<String>,
    pub foc_date: Option<String>,
}

fn issue_from_value(row: &Value) -> Option<MetronIssue> {
    Some(MetronIssue {
        number: text(row.get("number")).or_else(|| text(row.get("issue_number")))?,
        store_date: provider_day(row.get("store_date")),
        foc_date: provider_day(row.get("foc_date")),
    })
}

/// The earliest solicited issue whose on-sale day is still in the future.
/// Issues without a parseable `store_date` are never promoted to "next".
pub(crate) fn next_solicited(issues: &[MetronIssue], today: NaiveDate) -> Option<MetronIssue> {
    issues
        .iter()
        .filter(|issue| {
            issue
                .store_date
                .as_deref()
                .and_then(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").ok())
                .is_some_and(|day| day > today)
        })
        .min_by(|left, right| {
            left.store_date
                .cmp(&right.store_date)
                .then_with(|| left.number.cmp(&right.number))
        })
        .cloned()
}

async fn get_json(
    outbound: &Arc<dyn OutboundHttp>,
    path: &str,
    api_key: &str,
) -> Result<Value, MetronFailure> {
    let Some(api_key) = normalize_api_key(api_key) else {
        return Err(MetronFailure::NotConfigured);
    };
    let request = OutboundRequest {
        method: http::Method::GET,
        path: format!("{API_PREFIX}{}", path.trim_start_matches('/')),
        headers: vec![
            ("authorization".to_string(), format!("Bearer {api_key}")),
            ("accept".to_string(), "application/json".to_string()),
            (
                "user-agent".to_string(),
                "ComicPile/1.0 (series publication status)".to_string(),
            ),
        ],
        body: Bytes::new(),
    };
    let exchange = async {
        let response = outbound
            .send(HOST, request)
            .await
            .map_err(|_| MetronFailure::Unavailable { status: None })?;
        let status = response.status;
        if status == http::StatusCode::TOO_MANY_REQUESTS {
            let retry_after_seconds = response
                .headers
                .get("retry-after")
                .and_then(|header| header.to_str().ok())
                .and_then(|raw| parse_retry_after(raw, chrono::Utc::now()))
                .filter(|seconds| seconds.is_finite())
                .map(|seconds| seconds.clamp(1.0, 3600.0).ceil() as u32)
                .unwrap_or(60);
            return Err(MetronFailure::RateLimited {
                retry_after_seconds,
            });
        }
        if !status.is_success() {
            return Err(MetronFailure::Unavailable {
                status: Some(status.as_u16()),
            });
        }
        if response
            .headers
            .get("content-length")
            .and_then(|header| header.to_str().ok())
            .and_then(|length| length.parse::<usize>().ok())
            .is_some_and(|length| length > MAX_BODY)
        {
            return Err(MetronFailure::InvalidResponse);
        }
        let mut data = Vec::new();
        let mut body = response.body;
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|_| MetronFailure::Unavailable { status: None })?;
            if let Ok(bytes) = frame.into_data() {
                if data.len() + bytes.len() > MAX_BODY {
                    return Err(MetronFailure::InvalidResponse);
                }
                data.extend_from_slice(&bytes);
            }
        }
        serde_json::from_slice(&data).map_err(|_| MetronFailure::InvalidResponse)
    };
    tokio::time::timeout(PROVIDER_TIMEOUT, exchange)
        .await
        .map_err(|_| MetronFailure::Timeout)?
}

/// Resolve the Metron series for a ComicVine volume, then read its detail.
/// `Ok(None)` is a real no-match answer (the caller persists it); an `Err`
/// never claims the series does not exist.
pub(crate) async fn lookup_series(
    outbound: &Arc<dyn OutboundHttp>,
    api_key: &str,
    comicvine_volume_id: u32,
) -> Result<Option<MetronSeries>, MetronFailure> {
    let listing = get_json(
        outbound,
        &format!("series/?cv_id={comicvine_volume_id}"),
        api_key,
    )
    .await?;
    let rows = result_rows(&listing);
    let Some(id) = rows.iter().find_map(|row| positive_id(row)) else {
        return Ok(None);
    };
    let detail = get_json(outbound, &format!("series/{id}/"), api_key).await?;
    let matching = {
        let rows = result_rows(&detail);
        rows.into_iter()
            .find(|row| positive_id(row) == Some(id))
            .cloned()
    };
    let detail_row = matching.unwrap_or(detail);
    Ok(Some(MetronSeries::from_value(&detail_row).unwrap_or(
        MetronSeries {
            id,
            status: None,
            year_end: None,
            issue_count: None,
            modified: None,
            series_type: None,
        },
    )))
}

/// Solicited issues for one Metron series inside a bounded store-date range.
pub(crate) async fn issues_in_store_range(
    outbound: &Arc<dyn OutboundHttp>,
    api_key: &str,
    metron_series_id: i64,
    after: NaiveDate,
    before: NaiveDate,
) -> Result<Vec<MetronIssue>, MetronFailure> {
    let payload = get_json(
        outbound,
        &format!(
            "issue/?series_id={metron_series_id}\
             &store_date_range_after={after}&store_date_range_before={before}"
        ),
        api_key,
    )
    .await?;
    Ok(result_rows(&payload)
        .into_iter()
        .filter_map(issue_from_value)
        .collect())
}

/// Publishing facts for one Metron issue, matched by a shared provider id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MetronIssueFacts {
    pub metron_issue_id: i64,
    pub price: Option<String>,
    pub page_count: Option<i32>,
    pub upc: Option<String>,
    pub sku: Option<String>,
    /// Metron `foc_date` (final order cutoff / order cutoff date).
    pub order_cutoff_date: Option<String>,
    pub store_date: Option<String>,
    /// Grand Comics Database issue id, kept as the external-id text.
    pub gcd_issue_key: Option<String>,
    pub variant_metron_issue_ids: Vec<i64>,
    pub reprint_metron_issue_ids: Vec<i64>,
}

fn decimal_text(value: Option<&Value>) -> Option<String> {
    let raw = value?;
    if let Some(text) = raw.as_str() {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let number = trimmed.parse::<f64>().ok()?;
        if !number.is_finite() || number < 0.0 {
            return None;
        }
        return Some(trimmed.to_owned());
    }
    let number = raw.as_f64()?;
    if !number.is_finite() || number < 0.0 {
        return None;
    }
    // Preserve the JSON number's representation when possible.
    let rendered = raw.to_string();
    if rendered.contains('e') || rendered.contains('E') {
        let fixed = format!("{number:.2}");
        return Some(fixed.trim_end_matches('0').trim_end_matches('.').to_owned());
    }
    Some(rendered)
}

fn id_list(value: Option<&Value>) -> Vec<i64> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            if let Some(id) = positive_id(entry) {
                return Some(id);
            }
            entry
                .as_i64()
                .or_else(|| entry.as_str().and_then(|text| text.trim().parse().ok()))
                .filter(|id| *id > 0)
        })
        .collect()
}

fn issue_facts_from_value(value: &Value) -> Option<MetronIssueFacts> {
    let metron_issue_id = positive_id(value)?;
    let gcd_issue_key = value
        .get("gcd_id")
        .and_then(|raw| {
            raw.as_i64()
                .filter(|id| *id > 0)
                .map(|id| id.to_string())
                .or_else(|| {
                    raw.as_str()
                        .map(str::trim)
                        .filter(|text| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()))
                        .map(str::to_owned)
                })
        });
    let mut variant_metron_issue_ids = id_list(value.get("variants"));
    variant_metron_issue_ids.sort_unstable();
    variant_metron_issue_ids.dedup();
    let mut reprint_metron_issue_ids = id_list(value.get("reprints"));
    reprint_metron_issue_ids.sort_unstable();
    reprint_metron_issue_ids.dedup();
    Some(MetronIssueFacts {
        metron_issue_id,
        price: decimal_text(value.get("price")),
        page_count: integer(value.get("page")).or_else(|| integer(value.get("page_count"))),
        upc: text(value.get("upc")),
        sku: text(value.get("sku")),
        order_cutoff_date: provider_day(value.get("foc_date")),
        store_date: provider_day(value.get("store_date")).or_else(|| provider_day(value.get("cover_date"))),
        gcd_issue_key,
        variant_metron_issue_ids,
        reprint_metron_issue_ids,
    })
}

/// Resolve one Metron issue by ComicVine issue id, then read its detail.
/// `Ok(None)` is a real no-match answer (the caller persists it).
pub(crate) async fn lookup_issue_by_comicvine_id(
    outbound: &Arc<dyn OutboundHttp>,
    api_key: &str,
    comicvine_issue_id: u32,
) -> Result<Option<MetronIssueFacts>, MetronFailure> {
    let listing = get_json(
        outbound,
        &format!("issue/?cv_id={comicvine_issue_id}"),
        api_key,
    )
    .await?;
    let rows = result_rows(&listing);
    let Some(id) = rows.iter().find_map(|row| positive_id(row)) else {
        return Ok(None);
    };
    let detail = get_json(outbound, &format!("issue/{id}/"), api_key).await?;
    let matching = result_rows(&detail)
        .into_iter()
        .find(|row| positive_id(row) == Some(id))
        .cloned();
    let detail_row = matching.unwrap_or(detail);
    Ok(issue_facts_from_value(&detail_row).or(Some(MetronIssueFacts {
        metron_issue_id: id,
        price: None,
        page_count: None,
        upc: None,
        sku: None,
        order_cutoff_date: None,
        store_date: None,
        gcd_issue_key: None,
        variant_metron_issue_ids: Vec::new(),
        reprint_metron_issue_ids: Vec::new(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outbound::RecordingFakeOutbound;
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use serde_json::json;

    fn outbound_with(bodies: &[Value]) -> Arc<RecordingFakeOutbound> {
        let fake = Arc::new(RecordingFakeOutbound::new());
        for body in bodies {
            fake.push_ok(
                StatusCode::OK,
                HeaderMap::new(),
                Bytes::from(body.to_string()),
            );
        }
        fake
    }

    fn transport(fake: &Arc<RecordingFakeOutbound>) -> Arc<dyn OutboundHttp> {
        fake.clone()
    }

    /// Body-quoted shape: `?cv_id=` returns the series, detail carries
    /// `status`, `year_end`, `issue_count`, `modified`, `series_type`.
    #[tokio::test]
    async fn series_lookup_reads_status_and_end_year() {
        let fake = outbound_with(&[
            json!({"count": 1, "results": [{"id": 77, "cv_id": 160294}]}),
            json!({
                "id": 77,
                "status": "Cancelled",
                "year_end": 2011,
                "issue_count": 405,
                "modified": "2026-12-01T00:00:00Z",
                "series_type": "standard"
            }),
        ]);
        let series = lookup_series(&transport(&fake), "TESTKEY", 160294)
            .await
            .expect("provider answers")
            .expect("series matched");
        assert_eq!(series.id, 77);
        assert_eq!(series.status.as_deref(), Some("Cancelled"));
        assert_eq!(series.year_end, Some(2011));
        assert_eq!(series.issue_count, Some(405));
        assert_eq!(series.modified.as_deref(), Some("2026-12-01T00:00:00Z"));
        assert_eq!(series.series_type.as_deref(), Some("standard"));
        let calls = fake.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].host, HOST);
        assert_eq!(calls[0].path, "/api/series/?cv_id=160294");
        assert_eq!(calls[1].path, "/api/series/77/");
        assert!(calls[0].headers.iter().any(|(name, value)| {
            name.as_str() == "authorization" && value.as_str() == "Bearer TESTKEY"
        }));
    }

    #[tokio::test]
    async fn series_lookup_miss_is_none_not_an_error() {
        let fake = outbound_with(&[json!({"count": 0, "results": []})]);
        let series = lookup_series(&transport(&fake), "TESTKEY", 1)
            .await
            .expect("provider answers");
        assert_eq!(series, None);
        assert_eq!(fake.calls().len(), 1);
    }

    /// Body-quoted Uncanny X-Men case: Cancelled keeps its end year.
    #[tokio::test]
    async fn cancelled_series_keeps_year_end() {
        let fake = outbound_with(&[
            json!([{"id": 9, "cv_id": 3092}]),
            json!({"id": 9, "status": "Cancelled", "year_end": 2011}),
        ]);
        let series = lookup_series(&transport(&fake), "TESTKEY", 3092)
            .await
            .expect("provider answers")
            .expect("series matched");
        assert_eq!(series.status.as_deref(), Some("Cancelled"));
        assert_eq!(series.year_end, Some(2011));
    }

    #[tokio::test]
    async fn issues_keep_store_and_foc_dates_and_pick_the_next() {
        let fake = outbound_with(&[json!({
            "count": 3,
            "results": [
                {"number": "25", "store_date": "2026-10-28", "foc_date": "2026-10-05"},
                {"number": "27", "store_date": "2027-02-10", "foc_date": "2027-01-18"},
                {"number": "26", "store_date": "2027-01-13", "foc_date": "2027-01-04"}
            ]
        })]);
        let today = NaiveDate::parse_from_str("2026-12-20", "%Y-%m-%d").expect("day");
        let issues = issues_in_store_range(
            &transport(&fake),
            "TESTKEY",
            77,
            today,
            today + chrono::Duration::days(365),
        )
        .await
        .expect("provider answers");
        assert_eq!(issues.len(), 3);
        let next = next_solicited(&issues, today).expect("solicited next issue");
        assert_eq!(next.number, "26");
        assert_eq!(next.store_date.as_deref(), Some("2027-01-13"));
        assert_eq!(next.foc_date.as_deref(), Some("2027-01-04"));
        let path = &fake.calls()[0].path;
        assert!(path.starts_with("/api/issue/?series_id=77&store_date_range_after=2026-12-20"));
        assert!(path.contains("store_date_range_before=2027-12-20"));
    }

    #[tokio::test]
    async fn rate_limit_honors_retry_after() {
        let fake = Arc::new(RecordingFakeOutbound::new());
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", HeaderValue::from_static("120"));
        fake.push_ok(StatusCode::TOO_MANY_REQUESTS, headers, Bytes::new());
        assert_eq!(
            lookup_series(&transport(&fake), "TESTKEY", 1).await,
            Err(MetronFailure::RateLimited {
                retry_after_seconds: 120
            })
        );
    }

    #[tokio::test]
    async fn missing_key_fails_closed_without_a_request() {
        let fake = outbound_with(&[json!({"results": []})]);
        assert_eq!(
            lookup_series(&transport(&fake), "  ", 1).await,
            Err(MetronFailure::NotConfigured)
        );
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn provider_day_truncates_a_timestamp_and_rejects_garbage() {
        assert_eq!(
            provider_day(Some(&json!("2027-01-13T00:00:00Z"))).as_deref(),
            Some("2027-01-13")
        );
        assert_eq!(
            provider_day(Some(&json!("2027-01-13"))).as_deref(),
            Some("2027-01-13")
        );
        assert_eq!(provider_day(Some(&json!("not-a-day"))), None);
        assert_eq!(provider_day(None), None);
    }
}

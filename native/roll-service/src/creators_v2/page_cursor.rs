//! Opaque keyset cursors for the creator list, detail and series pages (#7606).
//!
//! Every paged creator read seeks on a total order that ends in a unique
//! tie-break (`creator:{id}` for the list, `issue_id` or the queue position
//! triple for a detail collection). A cursor is the last served row's sort key
//! encoded as base64url (no pad) JSON, so the next request runs a row-value
//! comparison in SQL or a range seek over the bounded creator snapshot instead
//! of re-reading and skipping rows. Cursors are bound to the order they were
//! issued for: replaying one against a different `sort` is rejected with `400`
//! rather than silently reshuffling the page.

use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde_json::Value;

const INVALID_LIST: &str = "Invalid creator list cursor";
const INVALID_DETAIL: &str = "Invalid creator detail cursor";
const INVALID_ISSUE: &str = "Invalid creator issue cursor";

fn encode_payload(payload: &Value) -> String {
    URL_SAFE_NO_PAD.encode(payload.to_string())
}

fn decode_payload(token: &str, message: &str) -> Result<Value, ApiError> {
    let invalid = || bad_request(message);
    if token.len() > 4096 {
        return Err(invalid());
    }
    let raw = URL_SAFE_NO_PAD
        .decode(token.trim_end_matches('='))
        .map_err(|_| invalid())?;
    serde_json::from_slice(&raw).map_err(|_| invalid())
}

fn invalid(message: &str) -> ApiError {
    bad_request(message)
}

// ---------------------------------------------------------------------------
// Creator list
// ---------------------------------------------------------------------------

/// The three `GET /api/v2/creators` browse orders and their total-order keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ListSort {
    /// `lower(display_name), creator:{id}`
    Name,
    /// `ratings_count DESC, lower(display_name), creator:{id}`
    RatingsCount,
    /// `average_rating DESC, ratings_count DESC, lower(display_name), creator:{id}`
    AverageRating,
}

impl ListSort {
    /// Unknown sorts fall back to the name order, matching the pre-keyset
    /// handler's `_ =>` arm, so the effective order is always nameable.
    pub(super) fn effective(requested: &str) -> Self {
        match requested {
            "ratings_count" => Self::RatingsCount,
            "average_rating" => Self::AverageRating,
            _ => Self::Name,
        }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::RatingsCount => "ratings_count",
            Self::AverageRating => "average_rating",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "name" => Some(Self::Name),
            "ratings_count" => Some(Self::RatingsCount),
            "average_rating" => Some(Self::AverageRating),
            _ => None,
        }
    }
}

/// Last served list row: the sort-key prefix plus the unique `creator:{id}` tie-break.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ListCursor {
    pub(super) sort: ListSort,
    pub(super) search: Option<String>,
    pub(super) min_ratings: i64,
    /// Rounded mean used by the list ordering; `average_rating` order only.
    pub(super) average: Option<f64>,
    /// Headline rating count of the last row; `ratings_count` and
    /// `average_rating` orders only.
    pub(super) count: Option<i64>,
    /// Lower-cased display name of the last row (every order).
    pub(super) name: String,
    pub(super) id: i64,
}

impl ListCursor {
    pub(super) fn encode(&self) -> String {
        let mut payload = serde_json::Map::new();
        payload.insert("s".into(), Value::from(self.sort.as_str()));
        payload.insert("q".into(), Value::from(self.search.clone()));
        payload.insert("m".into(), Value::from(self.min_ratings));
        if let Some(average) = self.average {
            payload.insert("a".into(), Value::from(average));
        }
        if let Some(count) = self.count {
            payload.insert("c".into(), Value::from(count));
        }
        payload.insert("n".into(), Value::from(self.name.clone()));
        payload.insert("i".into(), Value::from(self.id));
        encode_payload(&Value::Object(payload))
    }

    pub(super) fn decode(token: &str, sort: ListSort) -> Result<Self, ApiError> {
        let payload = decode_payload(token, INVALID_LIST)?;
        let object = payload.as_object().ok_or_else(|| invalid(INVALID_LIST))?;
        let cursor_sort = object
            .get("s")
            .and_then(Value::as_str)
            .and_then(ListSort::from_str)
            .ok_or_else(|| invalid(INVALID_LIST))?;
        if cursor_sort != sort {
            return Err(bad_request("creator list cursor does not match sort"));
        }
        let search = match object.get("q") {
            Some(Value::Null) => None,
            Some(Value::String(value)) => Some(value.clone()),
            _ => return Err(invalid(INVALID_LIST)),
        };
        let min_ratings = object
            .get("m")
            .and_then(Value::as_i64)
            .filter(|value| *value >= 0)
            .ok_or_else(|| invalid(INVALID_LIST))?;
        let name = object
            .get("n")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| invalid(INVALID_LIST))?;
        let id = object
            .get("i")
            .and_then(Value::as_i64)
            .ok_or_else(|| invalid(INVALID_LIST))?;
        let count = match object.get("c") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_i64().ok_or_else(|| invalid(INVALID_LIST))?),
        };
        let average = match object.get("a") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_f64().ok_or_else(|| invalid(INVALID_LIST))?),
        };
        let valid_keys = match sort {
            ListSort::Name => average.is_none() && count.is_none(),
            ListSort::RatingsCount => average.is_none() && count.is_some(),
            ListSort::AverageRating => average.is_some() && count.is_some(),
        };
        if !valid_keys
            || count.is_some_and(|count| count <= 0)
            || average.is_some_and(|average| !average.is_finite())
        {
            return Err(invalid(INVALID_LIST));
        }
        Ok(Self {
            sort: cursor_sort,
            search,
            min_ratings,
            average,
            count,
            name,
            id,
        })
    }
}

// ---------------------------------------------------------------------------
// Creator detail
// ---------------------------------------------------------------------------

/// Last served row of one `GET /api/v2/creators/{creator_key}` collection.
///
/// A detail page advances four collections with one token, so each carries its
/// own key. `None` marks a collection that produced no further row on the page
/// that issued the token; it stays empty for every later page instead of being
/// measured against a shared row offset.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct DetailCursor {
    /// Series groups: `(rated_issue_count DESC, lower(title), title, thread_id)`.
    pub(super) series: Option<SeriesCursor>,
    /// Rated and read-unrated issue rows, both ordered by `issue_id DESC`.
    pub(super) rated: Option<i64>,
    pub(super) read_unrated: Option<i64>,
    /// Upcoming issue rows: `(queue_position, position, issue_id) ASC`.
    pub(super) upcoming: Option<UpcomingCursor>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct SeriesCursor {
    pub(super) rated_issue_count: i64,
    pub(super) lower_title: String,
    pub(super) title: String,
    pub(super) thread_id: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct UpcomingCursor {
    pub(super) queue_position: i64,
    pub(super) position: i64,
    pub(super) issue_id: i64,
}

impl DetailCursor {
    pub(super) fn encode(&self) -> String {
        let mut payload = serde_json::Map::new();
        payload.insert(
            "s".into(),
            self.series
                .as_ref()
                .map(|series| {
                    Value::Array(vec![
                        Value::from(series.rated_issue_count),
                        Value::from(series.lower_title.clone()),
                        Value::from(series.title.clone()),
                        Value::from(series.thread_id),
                    ])
                })
                .unwrap_or(Value::Null),
        );
        payload.insert(
            "r".into(),
            self.rated.map(Value::from).unwrap_or(Value::Null),
        );
        payload.insert(
            "u".into(),
            self.read_unrated.map(Value::from).unwrap_or(Value::Null),
        );
        payload.insert(
            "p".into(),
            self.upcoming
                .as_ref()
                .map(|upcoming| {
                    Value::Array(vec![
                        Value::from(upcoming.queue_position),
                        Value::from(upcoming.position),
                        Value::from(upcoming.issue_id),
                    ])
                })
                .unwrap_or(Value::Null),
        );
        encode_payload(&Value::Object(payload))
    }

    pub(super) fn decode(token: &str) -> Result<Self, ApiError> {
        let payload = decode_payload(token, INVALID_DETAIL)?;
        let object = payload.as_object().ok_or_else(|| invalid(INVALID_DETAIL))?;
        let require = |key: &str| {
            object
                .get(key)
                .cloned()
                .ok_or_else(|| invalid(INVALID_DETAIL))
        };
        let series = match require("s")? {
            Value::Null => None,
            Value::Array(values) => {
                if values.len() != 4 {
                    return Err(invalid(INVALID_DETAIL));
                }
                let rated_issue_count =
                    values[0].as_i64().ok_or_else(|| invalid(INVALID_DETAIL))?;
                let lower_title = values[1]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| invalid(INVALID_DETAIL))?;
                let title = values[2]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| invalid(INVALID_DETAIL))?;
                let thread_id = values[3].as_i64().ok_or_else(|| invalid(INVALID_DETAIL))?;
                Some(SeriesCursor {
                    rated_issue_count,
                    lower_title,
                    title,
                    thread_id,
                })
            }
            _ => return Err(invalid(INVALID_DETAIL)),
        };
        let rated = match require("r")? {
            Value::Null => None,
            value => Some(value.as_i64().ok_or_else(|| invalid(INVALID_DETAIL))?),
        };
        let read_unrated = match require("u")? {
            Value::Null => None,
            value => Some(value.as_i64().ok_or_else(|| invalid(INVALID_DETAIL))?),
        };
        let upcoming = match require("p")? {
            Value::Null => None,
            Value::Array(values) => {
                if values.len() != 3 {
                    return Err(invalid(INVALID_DETAIL));
                }
                let number = |index: usize| {
                    values[index]
                        .as_i64()
                        .ok_or_else(|| invalid(INVALID_DETAIL))
                };
                Some(UpcomingCursor {
                    queue_position: number(0)?,
                    position: number(1)?,
                    issue_id: number(2)?,
                })
            }
            _ => return Err(invalid(INVALID_DETAIL)),
        };
        Ok(Self {
            series,
            rated,
            read_unrated,
            upcoming,
        })
    }
}

// ---------------------------------------------------------------------------
// Creator series issues
// ---------------------------------------------------------------------------

/// Last served issue id of a `.../series/{series_key}/issues` page (ordered by
/// `issue_id DESC`).
pub(super) fn encode_issue_cursor(last_issue_id: i64) -> String {
    encode_payload(&Value::Object(
        [("i".into(), Value::from(last_issue_id))]
            .into_iter()
            .collect(),
    ))
}

pub(super) fn decode_issue_cursor(token: &str) -> Result<i64, ApiError> {
    let payload = decode_payload(token, INVALID_ISSUE)?;
    payload
        .as_object()
        .and_then(|object| object.get("i"))
        .and_then(Value::as_i64)
        .ok_or_else(|| invalid(INVALID_ISSUE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list_cursor(sort: ListSort) -> ListCursor {
        ListCursor {
            sort,
            search: None,
            min_ratings: 0,
            average: matches!(sort, ListSort::AverageRating).then_some(4.25),
            count: matches!(sort, ListSort::RatingsCount | ListSort::AverageRating).then_some(7),
            name: "alan moore".into(),
            id: 4242,
        }
    }

    #[test]
    fn list_cursors_round_trip_per_sort_and_reject_malformed_input() {
        for sort in [
            ListSort::Name,
            ListSort::RatingsCount,
            ListSort::AverageRating,
        ] {
            let cursor = list_cursor(sort);
            assert_eq!(
                ListCursor::decode(&cursor.encode(), sort).unwrap(),
                cursor,
                "{:?} round trip",
                sort
            );
        }
        for bad in ["", "not-base64!", "e30", "W10"] {
            assert!(ListCursor::decode(bad, ListSort::Name).is_err(), "{bad}");
        }
        // A cursor issued for another order must not silently reshuffle.
        let name = list_cursor(ListSort::Name).encode();
        assert!(ListCursor::decode(&name, ListSort::RatingsCount).is_err());
        // Value counts have to match the order they claim.
        let mut payload =
            serde_json::json!({"s": "name", "n": "a", "i": 1, "c": 3, "q": null, "m": 0});
        let raw = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        assert!(ListCursor::decode(&raw, ListSort::Name).is_err());
        payload["s"] = serde_json::json!("ratings_count");
        let raw = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        assert!(ListCursor::decode(&raw, ListSort::RatingsCount).is_ok());
        let swapped = serde_json::json!({"s":"ratings_count","n":"a","i":1,"a":3.0,"q":null,"m":0});
        let raw = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&swapped).unwrap());
        assert!(ListCursor::decode(&raw, ListSort::RatingsCount).is_err());
        payload["s"] = serde_json::json!("nope");
        let raw = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap());
        assert!(ListCursor::decode(&raw, ListSort::Name).is_err());
    }

    #[test]
    fn detail_cursors_round_trip_and_mark_exhausted_collections() {
        let cursor = DetailCursor {
            series: Some(SeriesCursor {
                rated_issue_count: 6,
                lower_title: "watchmen".into(),
                title: "Watchmen".into(),
                thread_id: 9,
            }),
            rated: Some(120),
            read_unrated: None,
            upcoming: Some(UpcomingCursor {
                queue_position: 3,
                position: 12,
                issue_id: 7,
            }),
        };
        assert_eq!(DetailCursor::decode(&cursor.encode()).unwrap(), cursor);
        let empty = DetailCursor::default();
        assert_eq!(DetailCursor::decode(&empty.encode()).unwrap(), empty);
        for bad in ["", "e30", "eyJhIjogMX0"] {
            assert!(DetailCursor::decode(bad).is_err(), "{bad}");
        }
        let truncated = URL_SAFE_NO_PAD.encode(br#"{"s":[1,"a"],"r":null,"u":null,"p":null}"#);
        assert!(DetailCursor::decode(&truncated).is_err());
    }

    #[test]
    fn issue_cursors_round_trip_and_reject_other_shapes() {
        assert_eq!(decode_issue_cursor(&encode_issue_cursor(81)).unwrap(), 81);
        assert!(decode_issue_cursor("").is_err());
        assert!(decode_issue_cursor("eyJ4IjogMX0").is_err());
    }
}

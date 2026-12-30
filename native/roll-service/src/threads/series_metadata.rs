//! Confirmed provider series metadata projection for Queue rows.
//!
//! Split out of `threads.rs` (#8277) so the collection handler stays under
//! its file-size cap; behavior is unchanged.

use serde_json::Value;
use unicode_casefold::UnicodeCaseFold;

use super::QueueSeriesMetadata;

fn cleaned_text(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!collapsed.is_empty()).then_some(collapsed)
}

fn publication_year(metadata: &serde_json::Map<String, Value>) -> Option<i32> {
    if let Some(value) = metadata.get("start_year") {
        let year = match value {
            Value::Number(number) => number.as_i64().and_then(|v| i32::try_from(v).ok()),
            Value::String(text)
                if text.trim().len() == 4 && text.trim().chars().all(|c| c.is_ascii_digit()) =>
            {
                text.trim().parse().ok()
            }
            _ => None,
        };
        if year.is_some_and(|year| (1000..=9999).contains(&year)) {
            return year;
        }
    }
    for field in ["cover_date", "store_date"] {
        let Some(text) = metadata.get(field).and_then(Value::as_str) else {
            continue;
        };
        if let Some(matched) = find_year(text) {
            return Some(matched);
        }
    }
    None
}

fn find_year(text: &str) -> Option<i32> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index + 4 <= bytes.len() {
        if let Some(window) = text.get(index..index + 4) {
            if window.bytes().all(|byte| byte.is_ascii_digit()) {
                if let Ok(year) = window.parse::<i32>() {
                    if (1900..=2099).contains(&year) {
                        return Some(year);
                    }
                }
            }
        }
        index += 1;
    }
    None
}

/// Pick the volume label carried by confirmed series metadata.
///
/// A label that merely repeats the thread title used to be suppressed so the
/// Queue would not render "Superman · Superman". That suppression was
/// indistinguishable from *missing* metadata to the client: after an exact
/// issue unmap/remap the row showed "Volume unknown" even though the series
/// document still named the volume (#5487). Keep preferring a more specific
/// label when one exists, but fall back to the title-matching value rather
/// than reporting an unknown volume for confirmed metadata.
pub(crate) fn run_label(metadata: &serde_json::Map<String, Value>, title: &str) -> Option<String> {
    let normalized_title = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .case_fold()
        .collect::<String>();
    let mut candidates = Vec::new();
    if let Some(volume) = metadata.get("volume") {
        candidates.push(volume.get("name"));
    }
    candidates.push(metadata.get("volume_name"));
    candidates.push(metadata.get("name"));
    let mut title_match = None;
    for candidate in candidates.into_iter().flatten() {
        if let Some(label) = cleaned_text(Some(candidate)) {
            if label.case_fold().collect::<String>() != normalized_title {
                return Some(label);
            }
            if title_match.is_none() {
                title_match = Some(label);
            }
        }
    }
    title_match
}

fn publisher(metadata: &serde_json::Map<String, Value>) -> Option<String> {
    match metadata.get("publisher") {
        Some(Value::Object(value)) => cleaned_text(value.get("name")),
        value => cleaned_text(value),
    }
}

pub(crate) fn series_metadata(
    documents: &[Value],
    title: &str,
    publication: Option<&crate::series_publication::PublicationRow>,
) -> Option<QueueSeriesMetadata> {
    let metadata = documents.first()?.as_object()?;
    Some(QueueSeriesMetadata {
        year: publication_year(metadata),
        volume: run_label(metadata, title),
        publisher: publisher(metadata),
        publication: publication.and_then(crate::series_publication::publication_display),
    })
}

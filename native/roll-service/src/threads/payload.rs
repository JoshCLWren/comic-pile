//! Positional decoding of the one-statement Queue page payload (#8386).
//!
//! The page statement ships each row — and each nested tag, document,
//! publication, health and maintenance object — as a JSON array of values in
//! a fixed order instead of an object with repeated key names, so the payload
//! moves materially fewer bytes per page on a large library. This module is
//! the single place that turns those arrays back into the typed rows the
//! Queue handler uses; the served API contract is unchanged.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Keys of one decoded row object, in the order the statement emits them.
const ROW_KEYS: [&str; 19] = [
    "id",
    "title",
    "issues_remaining",
    "queue_position",
    "stored_position",
    "status",
    "last_activity_at",
    "is_blocked",
    "total_issues",
    "next_issue_number",
    "series_cover_image_url",
    "notes",
    "created_at",
    "manual_creator_credits",
    "tags",
    "series_documents",
    "series_publication",
    "health",
    "maintenance",
];

const TAG_KEYS: [&str; 8] = [
    "id",
    "name",
    "normalized_name",
    "scope",
    "owner_user_id",
    "color",
    "created_at",
    "updated_at",
];
const DOCUMENT_KEYS: [&str; 3] = ["name", "start_year", "publisher"];
const PUBLICATION_KEYS: [&str; 7] = [
    "match_state",
    "provider_status",
    "year_end",
    "next_issue_number",
    "next_store_date",
    "next_foc_date",
    "fallback_activity",
];
const HEALTH_KEYS: [&str; 5] = [
    "tracked_issue_count",
    "confirmed_issue_count",
    "needs_mapping_count",
    "needs_review_count",
    "metadata_missing_count",
];
const ISSUE_KEYS: [&str; 5] = [
    "issue_id",
    "issue_number",
    "status",
    "has_confirmed_identity",
    "cover_image_url",
];
const MAINTENANCE_KEYS: [&str; 6] = [
    "unmapped_issue_count",
    "mapped_missing_cover_count",
    "missing_cover_issue_count",
    "affected_issue_count",
    "affected_issues",
    "affected_issue_limit_reached",
];

fn object_from_array(value: Value, keys: &[&str]) -> Result<Value, String> {
    let Value::Array(elements) = value else {
        return Err(format!("expected an array of {} fields", keys.len()));
    };
    if elements.len() != keys.len() {
        return Err(format!(
            "expected an array of {} fields, got {}",
            keys.len(),
            elements.len()
        ));
    }
    Ok(Value::Object(
        keys.iter()
            .map(|key| (*key).to_string())
            .zip(elements)
            .collect(),
    ))
}

fn object_from_array_opt(value: Value, keys: &[&str]) -> Result<Value, String> {
    if value.is_null() {
        Ok(Value::Null)
    } else {
        object_from_array(value, keys)
    }
}

/// Decode an array of positional arrays into an array of objects.
fn keyed_array(value: Value, keys: &[&str]) -> Result<Value, String> {
    let Value::Array(items) = value else {
        return Err("expected an array of rows".to_string());
    };
    let items = items
        .into_iter()
        .map(|item| object_from_array(item, keys))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Value::Array(items))
}

fn maintenance_object(value: Value) -> Result<Value, String> {
    let Value::Array(mut elements) = value else {
        return Err("expected the maintenance array".to_string());
    };
    if elements.len() != MAINTENANCE_KEYS.len() {
        return Err(format!(
            "expected the maintenance array of {} fields, got {}",
            MAINTENANCE_KEYS.len(),
            elements.len()
        ));
    }
    let limit_reached = elements.pop().unwrap_or(Value::Null);
    let affected = keyed_array(elements.pop().unwrap_or(Value::Null), &ISSUE_KEYS)?;
    let mut ordered = vec![
        elements.next().unwrap_or(Value::Null),
        elements.next().unwrap_or(Value::Null),
        elements.next().unwrap_or(Value::Null),
        elements.next().unwrap_or(Value::Null),
        affected,
        limit_reached,
    ];
    let _ = &mut ordered;
    object_from_array(Value::Array(ordered), &MAINTENANCE_KEYS)
}

/// Rebuild the row object the pre-#8386 statement emitted, from positional
/// values. Kept so the derived [`super::PageRow`] layout stays the single
/// definition of the row shape.
fn row_object(values: Vec<Value>) -> Result<Value, String> {
    if values.len() != ROW_KEYS.len() {
        return Err(format!(
            "expected the page row of {} fields, got {}",
            ROW_KEYS.len(),
            values.len()
        ));
    }
    let mut object = serde_json::Map::with_capacity(ROW_KEYS.len());
    for (index, key) in ROW_KEYS.into_iter().enumerate() {
        let value = values[index].take();
        let value = match key {
            "tags" => keyed_array(value, &TAG_KEYS)?,
            "series_documents" => keyed_array(value, &DOCUMENT_KEYS)?,
            "series_publication" => object_from_array_opt(value, &PUBLICATION_KEYS)?,
            "health" => object_from_array_opt(value, &HEALTH_KEYS)?,
            "maintenance" => object_from_array_opt(value, &MAINTENANCE_KEYS).and_then(|v| {
                if v.is_null() {
                    Ok(v)
                } else {
                    maintenance_object(v)
                }
            })?,
            _ => value,
        };
        object.insert(key.to_string(), value);
    }
    Ok(Value::Object(object))
}

impl<'de> Deserialize<'de> for super::PageRow {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let values = Vec::<Value>::deserialize(deserializer)?;
        let object = row_object(values).map_err(serde::de::Error::custom)?;
        let wire: RowWire = serde_json::from_value(object).map_err(serde::de::Error::custom)?;
        Ok(wire.into())
    }
}

/// The row shape as this decoder hands it to serde, one field per key in
/// [`ROW_KEYS`], matching the pre-#8386 wire layout.
#[derive(Debug, Deserialize)]
struct RowWire {
    id: i32,
    title: String,
    issues_remaining: i32,
    queue_position: i32,
    stored_position: i32,
    status: String,
    last_activity_at: Option<String>,
    is_blocked: bool,
    total_issues: Option<i32>,
    next_issue_number: Option<String>,
    series_cover_image_url: Option<String>,
    notes: Option<String>,
    created_at: String,
    manual_creator_credits: Value,
    tags: Vec<super::ThreadTag>,
    series_documents: Vec<Value>,
    series_publication: Option<crate::series_publication::PublicationRow>,
    health: Option<super::MappingHealthRow>,
    maintenance: Option<crate::threads_maintenance::ThreadMaintenanceSummary>,
}

impl From<RowWire> for super::PageRow {
    fn from(wire: RowWire) -> Self {
        Self {
            id: wire.id,
            title: wire.title,
            issues_remaining: wire.issues_remaining,
            queue_position: wire.queue_position,
            stored_position: wire.stored_position,
            status: wire.status,
            last_activity_at: wire.last_activity_at,
            is_blocked: wire.is_blocked,
            total_issues: wire.total_issues,
            next_issue_number: wire.next_issue_number,
            series_cover_image_url: wire.series_cover_image_url,
            notes: wire.notes,
            created_at: wire.created_at,
            manual_creator_credits: wire.manual_creator_credits,
            tags: wire.tags,
            series_documents: wire.series_documents,
            series_publication: wire.series_publication,
            health: wire.health,
            maintenance: wire.maintenance,
        }
    }
}

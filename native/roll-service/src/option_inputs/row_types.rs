use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct RollTagFilterRow {
    pub include_mode: String,
    pub include_tag_ids: Vec<i32>,
    pub exclude_tag_ids: Vec<i32>,
}

/// Neutral default for a reader with no stored filter row: include nothing
/// as `any`, which `roll_tag_filter_query::is_active` reports as inert.
impl Default for RollTagFilterRow {
    fn default() -> Self {
        Self {
            include_mode: default_any(),
            include_tag_ids: vec![],
            exclude_tag_ids: vec![],
        }
    }
}

impl TryFrom<Vec<Value>> for RollTagFilterRow {
    type Error = String;
    /// The wire row is `[include_mode, include_tag_ids, exclude_tag_ids]`.
    /// Nothing is supplied for a reader with no filter row, so an entirely
    /// absent array keeps the neutral default. A present row fails closed:
    /// a malformed mode or tag id is a decode error, never a silent rewrite
    /// of the reader's tag filtering.
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.is_empty() {
            return Ok(Self::default());
        }
        if v.len() != 3 {
            return Err(format!("RollTagFilterRow expected 3 values, got {}", v.len()));
        }
        Ok(Self {
            include_mode: v[0].as_str().ok_or("include_mode")?.to_string(),
            include_tag_ids: tag_ids(&v[1])?,
            exclude_tag_ids: tag_ids(&v[2])?,
        })
    }
}

fn tag_ids(value: &Value) -> Result<Vec<i32>, String> {
    value
        .as_array()
        .ok_or("tag id list")?
        .iter()
        .map(|element| {
            let id = element.as_i64().ok_or("tag id")?;
            i32::try_from(id).map_err(|_| format!("tag id {id} is out of range"))
        })
        .collect()
}


/// Decode a required integer field. Values outside `i32` are a decode
/// error, never a silent truncation to a different id.
pub(crate) fn i32_field(value: &Value, name: &'static str) -> Result<i32, String> {
    let raw = value.as_i64().ok_or(name)?;
    i32::try_from(raw).map_err(|_| format!("{name} {raw} is out of range"))
}

/// Decode a nullable integer field. JSON null stays `None`; a present
/// value of the wrong type or out of range fails closed instead of
/// silently becoming `None`.
fn opt_i32_field(value: &Value, name: &'static str) -> Result<Option<i32>, String> {
    if value.is_null() {
        return Ok(None);
    }
    i32_field(value, name).map(Some)
}

/// Decode a nullable text field with the same fail-closed rule.
fn opt_str_field(value: &Value, name: &'static str) -> Result<Option<String>, String> {
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_str()
        .map(|text| Some(text.to_string()))
        .ok_or_else(|| name.to_string())
}

pub(crate) fn default_any() -> String {
    "any".to_string()
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct ThreadRow {
    pub id: i32,
    pub status: String,
    pub title: String,
    pub next_unread_issue_id: Option<i32>,
    pub is_blocked: bool,
    pub queue_position: i32,
}

impl TryFrom<Vec<Value>> for ThreadRow {
    type Error = String;
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.len() != 6 { return Err(format!("ThreadRow expected 6 values, got {}", v.len())); }
        Ok(Self {
            id: i32_field(&v[0], "id")?,
            status: v[1].as_str().ok_or("status")?.to_string(),
            title: v[2].as_str().ok_or("title")?.to_string(),
            next_unread_issue_id: opt_i32_field(&v[3], "next_unread_issue_id")?,
            is_blocked: v[4].as_bool().ok_or("is_blocked")?,
            queue_position: i32_field(&v[5], "queue_position")?,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct IssueRow {
    pub id: i32,
    pub thread_id: i32,
    pub position: i32,
    pub status: String,
    pub issue_number: String,
    pub on_sale_date: Option<String>,
    pub provider_on_sale_date: Option<String>,
}

impl TryFrom<Vec<Value>> for IssueRow {
    type Error = String;
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.len() != 7 { return Err(format!("IssueRow expected 7 values, got {}", v.len())); }
        Ok(Self {
            id: i32_field(&v[0], "id")?,
            thread_id: i32_field(&v[1], "thread_id")?,
            position: i32_field(&v[2], "position")?,
            status: v[3].as_str().ok_or("status")?.to_string(),
            issue_number: v[4].as_str().ok_or("issue_number")?.to_string(),
            on_sale_date: opt_str_field(&v[5], "on_sale_date")?,
            provider_on_sale_date: opt_str_field(&v[6], "provider_on_sale_date")?,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct ListRow {
    pub id: i32,
    pub mode: String,
    pub name: String,
}

impl TryFrom<Vec<Value>> for ListRow {
    type Error = String;
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.len() != 3 { return Err(format!("ListRow expected 3 values, got {}", v.len())); }
        Ok(Self {
            id: i32_field(&v[0], "id")?,
            mode: v[1].as_str().ok_or("mode")?.to_string(),
            name: v[2].as_str().ok_or("name")?.to_string(),
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct EntryRow {
    pub id: i32,
    pub list_id: i32,
    pub issue_id: i32,
    pub gate: String,
    pub skipped: bool,
}

impl TryFrom<Vec<Value>> for EntryRow {
    type Error = String;
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.len() != 5 { return Err(format!("EntryRow expected 5 values, got {}", v.len())); }
        Ok(Self {
            id: i32_field(&v[0], "id")?,
            list_id: i32_field(&v[1], "list_id")?,
            issue_id: i32_field(&v[2], "issue_id")?,
            gate: v[3].as_str().ok_or("gate")?.to_string(),
            skipped: v[4].as_bool().ok_or("skipped")?,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct PrerequisiteRow {
    pub id: i32,
    pub source_issue_id: i32,
    pub target_issue_id: i32,
    pub origin: Option<String>,
    pub classification: Option<String>,
    pub provenance: Option<String>,
}

impl TryFrom<Vec<Value>> for PrerequisiteRow {
    type Error = String;
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.len() != 6 { return Err(format!("PrerequisiteRow expected 6 values, got {}", v.len())); }
        Ok(Self {
            id: i32_field(&v[0], "id")?,
            source_issue_id: i32_field(&v[1], "source")?,
            target_issue_id: i32_field(&v[2], "target")?,
            origin: opt_str_field(&v[3], "origin")?,
            classification: opt_str_field(&v[4], "classification")?,
            provenance: opt_str_field(&v[5], "provenance")?,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct VolumeEvidenceRow {
    pub thread_id: i32,
    pub provider: String,
    pub external_id: String,
    pub entity_type: String,
}

impl TryFrom<Vec<Value>> for VolumeEvidenceRow {
    type Error = String;
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.len() != 4 { return Err(format!("VolumeEvidenceRow expected 4 values, got {}", v.len())); }
        Ok(Self {
            thread_id: i32_field(&v[0], "thread_id")?,
            provider: v[1].as_str().ok_or("provider")?.to_string(),
            external_id: v[2].as_str().ok_or("external_id")?.to_string(),
            entity_type: v[3].as_str().ok_or("entity_type")?.to_string(),
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct OverlapRow {
    pub list_id: i32,
    pub continuing_provider: String,
    pub continuing_external_id: String,
    pub waiting_provider: String,
    pub waiting_external_id: String,
}

impl TryFrom<Vec<Value>> for OverlapRow {
    type Error = String;
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.len() != 5 { return Err(format!("OverlapRow expected 5 values, got {}", v.len())); }
        Ok(Self {
            list_id: i32_field(&v[0], "list_id")?,
            continuing_provider: v[1].as_str().ok_or("cp")?.to_string(),
            continuing_external_id: v[2].as_str().ok_or("ce")?.to_string(),
            waiting_provider: v[3].as_str().ok_or("wp")?.to_string(),
            waiting_external_id: v[4].as_str().ok_or("we")?.to_string(),
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct ExclusionRow {
    pub issue_id: Option<i32>,
    pub thread_id: Option<i32>,
    pub provider: Option<String>,
    pub external_volume_id: Option<String>,
}

impl TryFrom<Vec<Value>> for ExclusionRow {
    type Error = String;
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.len() != 4 { return Err(format!("ExclusionRow expected 4 values, got {}", v.len())); }
        Ok(Self {
            issue_id: opt_i32_field(&v[0], "issue_id")?,
            thread_id: opt_i32_field(&v[1], "thread_id")?,
            provider: opt_str_field(&v[2], "provider")?,
            external_volume_id: opt_str_field(&v[3], "external_volume_id")?,
        })
    }
}


#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct IssueVolumeRow {
    pub issue_id: i32,
    pub provider: String,
    pub external_id: String,
}

impl TryFrom<Vec<Value>> for IssueVolumeRow {
    type Error = String;
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.len() != 3 { return Err(format!("IssueVolumeRow expected 3 values, got {}", v.len())); }
        Ok(Self {
            issue_id: i32_field(&v[0], "issue_id")?,
            provider: v[1].as_str().ok_or("provider")?.to_string(),
            external_id: v[2].as_str().ok_or("external_id")?.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, String> {
        serde_json::from_value(value).map_err(|error| error.to_string())
    }

    #[test]
    fn required_ids_outside_i32_fail_instead_of_truncating() {
        let row: Result<ThreadRow, String> = decode(serde_json::json!([
            4_294_967_297_i64, "active", "Title", null, false, 0
        ]));
        assert!(row.is_err(), "an out-of-range thread id must not wrap");
    }

    #[test]
    fn nullable_fields_keep_null_but_reject_wrong_types() {
        let ok: ThreadRow = decode(serde_json::json!([
            1, "active", "Title", null, false, 0
        ]))
        .expect("null next unread issue stays None");
        assert_eq!(ok.next_unread_issue_id, None);

        let wrong_type: Result<ThreadRow, String> = decode(serde_json::json!([
            1, "active", "Title", "7", false, 0
        ]));
        assert!(wrong_type.is_err(), "a string id must not become None");

        let wrong_date: Result<IssueRow, String> = decode(serde_json::json!([
            1, 2, 0, "unread", "1", 20260101, null
        ]));
        assert!(wrong_date.is_err(), "a numeric date must not become None");
    }
}

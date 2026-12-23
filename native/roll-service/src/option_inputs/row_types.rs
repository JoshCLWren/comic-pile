use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct RollTagFilterRow {
    pub include_mode: String,
    pub include_tag_ids: Vec<i32>,
    pub exclude_tag_ids: Vec<i32>,
}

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

impl ThreadRow {
    fn jsonb_args(&self) -> (i32, String, String, Option<i32>, bool, i32) {
        (self.id, self.status.clone(), self.title.clone(), self.next_unread_issue_id, self.is_blocked, self.queue_position)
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

impl IssueRow {
    fn jsonb_args(&self) -> (i32, i32, i32, String, String, Option<String>, Option<String>) {
        (self.id, self.thread_id, self.position, self.status, self.issue_number, self.on_sale_date.clone(), self.provider_on_sale_date.clone())
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct ListRow {
    pub id: i32,
    pub mode: String,
    pub name: String,
}

impl ListRow {
    fn jsonb_args(&self) -> (i32, String, String) {
        (self.id, self.mode, self.name)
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

impl EntryRow {
    fn jsonb_args(&self) -> (i32, i32, i32, String, bool) {
        (self.id, self.list_id, self.issue_id, self.gate, self.skipped)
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

impl PrerequisiteRow {
    fn jsonb_args(&self) -> (i32, i32, i32, Option<String>, Option<String>, Option<String>) {
        (self.id, self.source_issue_id, self.target_issue_id, self.origin, self.classification, self.provenance)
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

impl VolumeEvidenceRow {
    fn jsonb_args(&self) -> (i32, String, String, String) {
        (self.thread_id, self.provider, self.external_id, self.entity_type)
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

impl OverlapRow {
    fn jsonb_args(&self) -> (i32, String, String, String, String) {
        (self.list_id, self.continuing_provider, self.continuing_external_id, self.waiting_provider, self.waiting_external_id)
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

impl ExclusionRow {
    fn jsonb_args(&self) -> (Option<i32>, Option<i32>, Option<String>, Option<String>) {
        (self.issue_id, self.thread_id, self.provider, self.external_volume_id)
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct IssueVolumeRow {
    pub issue_id: i32,
    pub provider: String,
    pub external_id: String,
}

impl IssueVolumeRow {
    fn jsonb_args(&self) -> (i32, String, String) {
        (self.issue_id, self.provider, self.external_id)
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct TagHitRow {
    pub target_type: String,
    pub target_id: i32,
    pub tag_id: i32,
}

impl TagHitRow {
    fn jsonb_args(&self) -> (String, i32, i32) {
        (self.target_type, self.target_id, self.tag_id)
    }
}

// Shared column-order constants
pub const THREAD_ROW_ORDER: &[&str] = &["id", "status", "title", "next_unread_issue_id", "is_blocked", "queue_position"];
pub const ISSUE_ROW_ORDER: &[&str] = &["id", "thread_id", "position", "status", "issue_number", "on_sale_date", "provider_on_sale_date"];
pub const LIST_ROW_ORDER: &[&str] = &["id", "mode", "name"];
pub const ENTRY_ROW_ORDER: &[&str] = &["id", "list_id", "issue_id", "gate", "skipped"];
pub const PREREQUISITE_ROW_ORDER: &[&str] = &["id", "source_issue_id", "target_issue_id", "origin", "classification", "provenance"];
pub const VOLUME_EVIDENCE_ROW_ORDER: &[&str] = &["thread_id", "provider", "external_id", "entity_type"];
pub const OVERLAP_ROW_ORDER: &[&str] = &["list_id", "continuing_provider", "continuing_external_id", "waiting_provider", "waiting_external_id"];
pub const EXCLUSION_ROW_ORDER: &[&str] = &["issue_id", "thread_id", "provider", "external_volume_id"];
pub const ISSUE_VOLUME_ROW_ORDER: &[&str] = &["issue_id", "provider", "external_id"];
pub const TAG_HIT_ROW_ORDER: &[&str] = &["target_type", "target_id", "tag_id"];
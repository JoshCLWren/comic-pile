use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(try_from = "Vec<Value>")]
pub(crate) struct RollTagFilterRow {
    pub include_mode: String,
    pub include_tag_ids: Vec<i32>,
    pub exclude_tag_ids: Vec<i32>,
}

impl TryFrom<Vec<Value>> for RollTagFilterRow {
    type Error = String;
    fn try_from(v: Vec<Value>) -> Result<Self, Self::Error> {
        if v.is_empty() {
            return Ok(Self { include_mode: default_any(), include_tag_ids: vec![], exclude_tag_ids: vec![] });
        }
        let include_mode = v.first().and_then(|x| x.as_str()).unwrap_or("any").to_string();
        let include_tag_ids = v.get(1).and_then(|x| x.as_array())
            .map(|a| a.iter().filter_map(|y| y.as_i64().map(|z| z as i32)).collect())
            .unwrap_or_default();
        let exclude_tag_ids = v.get(2).and_then(|x| x.as_array())
            .map(|a| a.iter().filter_map(|y| y.as_i64().map(|z| z as i32)).collect())
            .unwrap_or_default();
        Ok(Self { include_mode, include_tag_ids, exclude_tag_ids })
    }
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
            id: v[0].as_i64().ok_or("id")? as i32,
            status: v[1].as_str().ok_or("status")?.to_string(),
            title: v[2].as_str().ok_or("title")?.to_string(),
            next_unread_issue_id: v[3].as_i64().map(|x| x as i32),
            is_blocked: v[4].as_bool().ok_or("is_blocked")?,
            queue_position: v[5].as_i64().ok_or("queue_position")? as i32,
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
            id: v[0].as_i64().ok_or("id")? as i32,
            thread_id: v[1].as_i64().ok_or("thread_id")? as i32,
            position: v[2].as_i64().ok_or("position")? as i32,
            status: v[3].as_str().ok_or("status")?.to_string(),
            issue_number: v[4].as_str().unwrap_or("").to_string(),
            on_sale_date: v[5].as_str().map(|s| s.to_string()),
            provider_on_sale_date: v[6].as_str().map(|s| s.to_string()),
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
            id: v[0].as_i64().ok_or("id")? as i32,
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
            id: v[0].as_i64().ok_or("id")? as i32,
            list_id: v[1].as_i64().ok_or("list_id")? as i32,
            issue_id: v[2].as_i64().ok_or("issue_id")? as i32,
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
            id: v[0].as_i64().ok_or("id")? as i32,
            source_issue_id: v[1].as_i64().ok_or("source")? as i32,
            target_issue_id: v[2].as_i64().ok_or("target")? as i32,
            origin: v[3].as_str().map(|s| s.to_string()),
            classification: v[4].as_str().map(|s| s.to_string()),
            provenance: v[5].as_str().map(|s| s.to_string()),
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
            thread_id: v[0].as_i64().ok_or("thread_id")? as i32,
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
            list_id: v[0].as_i64().ok_or("list_id")? as i32,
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
            issue_id: v[0].as_i64().map(|x| x as i32),
            thread_id: v[1].as_i64().map(|x| x as i32),
            provider: v[2].as_str().map(|s| s.to_string()),
            external_volume_id: v[3].as_str().map(|s| s.to_string()),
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
            issue_id: v[0].as_i64().ok_or("issue_id")? as i32,
            provider: v[1].as_str().ok_or("provider")?.to_string(),
            external_id: v[2].as_str().ok_or("external_id")?.to_string(),
        })
    }
}

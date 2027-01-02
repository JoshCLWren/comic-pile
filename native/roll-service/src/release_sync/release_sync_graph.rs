//! Collection-exclusion snapshot used by release sync's per-source guard.

use crate::{db, ApiError};

#[derive(Debug, Default)]
pub(super) struct Exclusions {
    volume_ids: std::collections::HashSet<i32>,
    thread_ids: std::collections::HashSet<i32>,
    issue_ids: std::collections::HashSet<i32>,
}

impl Exclusions {
    pub(super) fn excludes_source(&self, thread_id: i32, volume_id: i32) -> bool {
        self.thread_ids.contains(&thread_id) || self.volume_ids.contains(&volume_id)
    }

    pub(super) fn excludes_issue(&self, issue_id: i32, thread_id: i32) -> bool {
        self.issue_ids.contains(&issue_id) || self.thread_ids.contains(&thread_id)
    }

    /// Whether an identity carrying this volume evidence is excluded.
    /// Normalization matches the blocked snapshot's volume evidence.
    pub(super) fn excludes_volume(&self, provider: &str, volume: &str) -> bool {
        let (provider, volume) = crate::option_inputs::normalize_volume(provider, volume);
        if provider != "comicvine" {
            return false;
        }
        match volume.parse::<i32>() {
            Ok(id) => self.volume_ids.contains(&id),
            Err(_) => false,
        }
    }
}

pub(super) async fn load_release_exclusions(
    connection: &impl deadpool_postgres::GenericClient,
    user_id: i32,
) -> Result<Exclusions, ApiError> {
    let rows = connection
        .query(
            "SELECT provider, external_volume_id, thread_id, issue_id \
             FROM collection_exclusions WHERE user_id = $1 ORDER BY id",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut out = Exclusions::default();
    for row in &rows {
        let provider: Option<String> = row.get(0);
        let external_volume_id: Option<String> = row.get(1);
        let thread_id: Option<i32> = row.get(2);
        let issue_id: Option<i32> = row.get(3);
        if let Some(tid) = thread_id {
            out.thread_ids.insert(tid);
        }
        if let Some(iid) = issue_id {
            out.issue_ids.insert(iid);
        }
        if provider.as_deref() == Some("comicvine") {
            if let Some(vol) = external_volume_id {
                let text = vol.trim().strip_prefix("4050-").unwrap_or(vol.trim());
                if !text.chars().all(|c| c.is_ascii_digit()) || text.is_empty() {
                    return Err(ApiError::Internal(
                        "Collection exclusion has an invalid ComicVine volume identity".to_string(),
                    ));
                }
                if let Ok(id) = text.parse::<i32>() {
                    out.volume_ids.insert(id);
                }
            }
        }
    }
    Ok(out)
}

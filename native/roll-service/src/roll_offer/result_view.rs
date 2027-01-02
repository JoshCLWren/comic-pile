//! Result view model carried on the Roll offer (#7497, part of #7500).
//!
//! The Roll result screen showed the offered comic by calling four other
//! routes after every roll. This module builds the same display data in one
//! SQL statement from stored rows only, so the offer response carries it.
//! The offer path makes no ComicVine call.
//!
//! Each field has the same source as the route the screen called before:
//!
//! | Field | Source (same rule as) |
//! |---|---|
//! | `series_title`, `issue_number`, `cover_url` | `POST /api/v2/issues/cards` |
//! | `story_title`, `cover_date`, `credits` | `GET /api/v2/issues/{id}/comicvine` |
//! | `tags` | `GET /api/v2/tags/effective/issues/{id}` |
//! | `reason` | the offer's own `explanation` |
use crate::{auth::AuthenticatedUser, comicvine_issue, db, ApiError};
use serde::Serialize;
use serde_json::Value;

/// Provider roles that the result screen shows as credits.
const CREDIT_ROLES: [&str; 4] = ["writer", "artist", "penciler", "penciller"];

/// One credited creator for one shown role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct RollResultCredit {
    /// Credited display name.
    pub name: String,
    /// Provider role, for example `writer` or `artist`.
    pub role: String,
}

/// Effective tags of the offered issue, grouped for display.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct RollResultTags {
    /// `character:` tags without the prefix.
    pub characters: Vec<String>,
    /// `team:` tags without the prefix.
    pub teams: Vec<String>,
    /// Every other effective tag, by its own name.
    pub other: Vec<String>,
}

/// Display data for the offered comic, built from stored data only.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct RollResultView {
    /// Series (thread) title, as the issue cards route returns it.
    pub series_title: String,
    /// Reader's issue number, as the issue cards route returns it.
    pub issue_number: String,
    /// Story title from confirmed ComicVine metadata.
    #[schema(required)]
    pub story_title: Option<String>,
    /// Stored provider cover URL for a confirmed mapping. Never image bytes.
    #[schema(required)]
    pub cover_url: Option<String>,
    /// Cover date from confirmed ComicVine metadata.
    #[schema(required)]
    pub cover_date: Option<String>,
    /// Writer and artist credits from confirmed ComicVine metadata.
    pub credits: Vec<RollResultCredit>,
    /// Effective tags (issue, thread and Reading Lists), grouped.
    pub tags: RollResultTags,
    /// The offer's reading-order explanation, when it has one.
    #[schema(required)]
    pub reason: Option<String>,
}

/// One statement: card columns, the confirmed metadata row and the effective
/// tag names. Each `LATERAL` copies the selection rule of its source route.
fn result_view_sql() -> String {
    // metadata-json-archive-read: the roll offer cover still parses the archive JSON; the typed comicvine_issues.cover_image_url switch is pending (#7575)
    let cover = crate::issue_cover::cover_sql("x.metadata_json");
    let election = crate::mapping_election::order_by("m");
    format!(
        "SELECT t.title, i.issue_number, card.cover_url, meta.metadata,
                ARRAY(
                    SELECT v.name FROM (
                        SELECT DISTINCT tg.id, tg.name, tg.scope, tg.normalized_name
                        FROM tag_assignments_arc a JOIN tags tg ON tg.id = a.tag_id
                        WHERE (tg.scope = 'global' OR tg.owner_user_id = $1)
                          AND (a.issue_id = i.id
                            OR a.thread_id = i.thread_id
                            OR (a.custom_cbl_list_id IN (
                                SELECT l.id FROM custom_cbl_lists l
                                JOIN custom_cbl_entries e ON e.list_id = l.id
                                WHERE e.issue_id = i.id AND l.user_id = $1)))
                    ) v
                    ORDER BY v.scope DESC, v.normalized_name, v.id
                ) AS tag_names
         FROM issues i
         JOIN threads t ON t.id = i.thread_id
         LEFT JOIN LATERAL (
             SELECT CASE WHEN m.status = 'confirmed' THEN {cover} ELSE NULL END AS cover_url
             FROM issue_external_identity_mappings m
             JOIN external_identities x ON x.id = m.external_identity_id
             WHERE m.issue_id = i.id AND x.entity_type = 'issue'
               AND m.status <> 'rejected'
               AND x.provider = 'comicvine'
             ORDER BY (m.status = 'confirmed') DESC, {election}
             LIMIT 1
         ) card ON true
         LEFT JOIN LATERAL (
             -- metadata-json-archive-read: the roll offer view still projects the raw archive for story title, cover date and credits (#7575)
             SELECT ei.metadata_json::jsonb AS metadata
             FROM issue_external_identity_mappings iem
             JOIN external_identities ei ON ei.id = iem.external_identity_id
             WHERE iem.issue_id = i.id AND iem.status = 'confirmed'
               AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
             ORDER BY iem.confidence DESC NULLS LAST, ei.id
             LIMIT 1
         ) meta ON true
         WHERE i.id = $2 AND t.user_id = $1"
    )
}

/// Load the result view for the offered issue on the caller's connection.
///
/// Returns `None` when the offer names no issue or the issue is not the
/// reader's. The display block is optional: it never fails an offer that
/// already committed.
pub(crate) async fn load(
    conn: &tokio_postgres::Client,
    user: AuthenticatedUser,
    issue_id: Option<i32>,
    reason: Option<String>,
) -> Result<Option<RollResultView>, ApiError> {
    let Some(issue_id) = issue_id else {
        return Ok(None);
    };
    let row = conn
        .query_opt(&result_view_sql(), &[&user.id(), &issue_id])
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let metadata: Option<Value> = row.try_get(3).map_err(db::query_error)?;
    let tag_names: Vec<String> = row.try_get(4).map_err(db::query_error)?;
    let metadata = metadata.unwrap_or(Value::Null);
    Ok(Some(RollResultView {
        series_title: row.try_get(0).map_err(db::query_error)?,
        issue_number: row.try_get(1).map_err(db::query_error)?,
        story_title: comicvine_issue::as_string(&metadata["name"]),
        cover_url: row.try_get(2).map_err(db::query_error)?,
        cover_date: comicvine_issue::as_string(&metadata["cover_date"]),
        credits: credits(&metadata),
        tags: group_tags(tag_names),
        reason,
    }))
}

/// Writer and artist credits, one entry per shown role, in provider order.
pub(crate) fn credits(metadata: &Value) -> Vec<RollResultCredit> {
    let mut shown = Vec::new();
    for creator in comicvine_issue::creators(metadata) {
        for role in creator.roles() {
            if CREDIT_ROLES.contains(&role.to_ascii_lowercase().as_str()) {
                shown.push(RollResultCredit {
                    name: creator.name().to_owned(),
                    role: role.clone(),
                });
            }
        }
    }
    shown
}

/// Strip a namespace prefix, ignoring case. Returns the trimmed display name.
fn strip_namespace<'a>(name: &'a str, prefix: &str) -> Option<&'a str> {
    let head = name.get(..prefix.len())?;
    if !head.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let rest = name[prefix.len()..].trim();
    (!rest.is_empty()).then_some(rest)
}

/// Group effective tag names for display. Character/team facts come from
/// shared comic facts (#7795), not from `kind:` tag names.
pub(crate) fn group_tags(names: Vec<String>) -> RollResultTags {
    RollResultTags {
        characters: Vec::new(),
        teams: Vec::new(),
        other: names,
    }
}

/// Character and team names from shared comic facts (#7795).
pub(crate) fn fact_names(
    facts: &[crate::comic_facts::ComicFact],
    fact_kind: &str,
) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut names = Vec::new();
    for fact in facts {
        if fact.fact_kind != fact_kind {
            continue;
        }
        let key = fact.entity_display_name.trim().to_ascii_lowercase();
        if seen.insert(key) {
            names.push(fact.entity_display_name.clone());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tags_lose_only_the_character_and_team_prefixes() {
        let tags = group_tags(vec![
            "Character:Wolverine".into(),
            "team: X-Men".into(),
            "character:".into(),
            "favorite".into(),
            "roll:skip".into(),
        ]);
        assert_eq!(tags.characters, vec!["Wolverine"]);
        assert_eq!(tags.teams, vec!["X-Men"]);
        assert_eq!(tags.other, vec!["character:", "favorite", "roll:skip"]);
    }

    #[test]
    fn credits_keep_writer_and_artist_roles_in_provider_order() {
        let metadata = json!({"person_credits": [
            {"id": 1, "name": "Chris Claremont", "role": "writer"},
            {"id": 2, "name": "John Byrne", "role": "penciler, cover"},
            {"id": 3, "name": "Tom Orzechowski", "role": "letterer"},
            {"id": 2, "name": "John Byrne", "role": "artist"}
        ]});
        assert_eq!(
            credits(&metadata),
            vec![
                RollResultCredit {
                    name: "Chris Claremont".into(),
                    role: "writer".into()
                },
                RollResultCredit {
                    name: "John Byrne".into(),
                    role: "penciler".into()
                },
                RollResultCredit {
                    name: "John Byrne".into(),
                    role: "artist".into()
                },
            ]
        );
    }

    #[test]
    fn missing_metadata_gives_no_credits() {
        assert!(credits(&Value::Null).is_empty());
    }
}

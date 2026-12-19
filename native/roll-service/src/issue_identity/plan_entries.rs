use super::*;

pub(super) fn calculate_adoption_plan_entries(
    entries: &[serde_json::Map<String, JsonValue>],
    series_decisions: &std::collections::HashMap<String, bool>,
    entry_decisions: &std::collections::HashMap<String, bool>,
) -> Vec<serde_json::Map<String, JsonValue>> {
    let mut planned = Vec::new();
    for source_entry in entries {
        let mut entry = source_entry.clone();
        let position = j_i32(&entry, "cbl_position");
        let sgid = entry
            .get("series_group_id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| cbl_series_group_id(&entry));
        entry.insert(
            "series_group_id".to_string(),
            JsonValue::String(sgid.clone()),
        );
        let entry_key = entry
            .get("cbl_entry_id")
            .and_then(|v| {
                if v.is_null() {
                    None
                } else {
                    Some(v.as_i64().unwrap_or(position as i64).to_string())
                }
            })
            .unwrap_or_else(|| position.to_string());
        let resolution_status = j_str(&entry, "resolution_status");
        let ambiguous_canonical = resolution_status == "resolved_via_comicvine_canonical_ambiguous";
        let resolved = entry
            .get("resolved_issue_id")
            .map(|v| !v.is_null())
            .unwrap_or(false)
            && !ambiguous_canonical;
        let importable = resolution_status == "no_owned_issue_for_comicvine_id";
        let selectable = resolved || importable;
        entry.insert(
            "adoption_class".to_string(),
            JsonValue::String(
                if resolved {
                    "existing"
                } else if importable {
                    "missing_importable"
                } else {
                    "ambiguous_unresolved"
                }
                .to_string(),
            ),
        );
        let collection_excluded = j_bool(&entry, "collection_excluded");
        let decision = if collection_excluded {
            let reason = j_opt_str(&entry, "collection_exclusion_reason").unwrap_or_default();
            let chosen = entry_decisions
                .get(&entry_key)
                .copied()
                .or(series_decisions.get(&sgid).copied())
                .unwrap_or(true);
            if reason == "collection_identity_requires_review" && chosen {
                "unresolved".to_string()
            } else {
                "excluded".to_string()
            }
        } else if !selectable {
            let chosen = entry_decisions
                .get(&entry_key)
                .copied()
                .or(series_decisions.get(&sgid).copied())
                .unwrap_or(true);
            if !chosen {
                "excluded".to_string()
            } else {
                "unresolved".to_string()
            }
        } else {
            let default_selected = resolved || importable;
            let selected = entry_decisions
                .get(&entry_key)
                .copied()
                .or(series_decisions.get(&sgid).copied())
                .unwrap_or(default_selected);
            if selected {
                if resolved {
                    "included_existing".to_string()
                } else {
                    "would_create_missing".to_string()
                }
            } else {
                let explicit = entry_decisions.contains_key(&entry_key)
                    || series_decisions.contains_key(&sgid);
                if explicit {
                    "excluded".to_string()
                } else {
                    "awaiting_opt_in".to_string()
                }
            }
        };
        let adopted = matches!(
            decision.as_str(),
            "included_existing" | "would_create_missing"
        );
        entry.insert("adoption_decision".to_string(), JsonValue::String(decision));
        entry.insert("adopted".to_string(), JsonValue::Bool(adopted));
        planned.push(entry);
    }
    planned
}

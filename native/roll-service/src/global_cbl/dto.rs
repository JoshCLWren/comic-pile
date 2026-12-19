//! DTO conversions from domain records to global CBL API response types.

use crate::global_cbl::{
    api::{
        GlobalCblDefinitionDetail, GlobalCblDefinitionEntry, GlobalCblDefinitionSummary,
        GlobalCblUnresolvedReference,
    },
    domain::{DefinitionDetailRecord, DefinitionSummaryRecord, UnresolvedReferenceRecord},
};

pub(crate) fn summary_dto(
    record: &DefinitionSummaryRecord,
    user_id: i32,
) -> GlobalCblDefinitionSummary {
    GlobalCblDefinitionSummary {
        id: record.id,
        definition_key: record.definition_key.clone(),
        name: record.name.clone(),
        description: record.description.clone(),
        mode: record.mode.clone(),
        authority_user_id: record.authority_user_id,
        is_authority: record.authority_user_id == user_id,
        // Another reader's personal list id is never exposed (#7355).
        authority_custom_cbl_list_id: record
            .authority_custom_cbl_list_id
            .filter(|_| record.authority_user_id == user_id),
        source_cbl_source_list_id: record.source_cbl_source_list_id,
        source_path: record.source_path.clone(),
        source_repository: record.source_repository.clone(),
        source_revision_sha: record.source_revision_sha.clone(),
        source_content_hash: record.source_content_hash.clone(),
        revision: record.revision.clone(),
        created_at: record.created_at.clone(),
        updated_at: record.updated_at.clone(),
        entry_count: record.entry_count,
        adopter_count: record.adopter_count,
        my_adoption_id: record.my_adoption_id,
        my_custom_cbl_list_id: record.my_custom_cbl_list_id,
        my_resolved_entry_count: record.my_resolved_entry_count,
        my_unresolved_reference_count: record.my_unresolved_reference_count,
    }
}

pub(crate) fn unresolved_dto(record: &UnresolvedReferenceRecord) -> GlobalCblUnresolvedReference {
    GlobalCblUnresolvedReference {
        id: record.id,
        definition_id: record.definition_id,
        custom_cbl_list_id: record.custom_cbl_list_id,
        position: record.position,
        external_issue_identity_id: record.external_issue_identity_id,
        external_series_identity_id: record.external_series_identity_id,
        series_name: record.series_name.clone(),
        issue_number: record.issue_number.clone(),
        volume_year: record.volume_year,
        publication_year: record.publication_year,
        evidence: record.evidence_json.clone(),
    }
}

pub(crate) fn detail_dto(
    record: &DefinitionDetailRecord,
    user_id: i32,
) -> GlobalCblDefinitionDetail {
    let summary = summary_dto(&record.summary, user_id);
    GlobalCblDefinitionDetail {
        id: summary.id,
        definition_key: summary.definition_key,
        name: summary.name,
        description: summary.description,
        mode: summary.mode,
        authority_user_id: summary.authority_user_id,
        is_authority: summary.is_authority,
        authority_custom_cbl_list_id: summary.authority_custom_cbl_list_id,
        source_cbl_source_list_id: summary.source_cbl_source_list_id,
        source_path: summary.source_path,
        source_repository: summary.source_repository,
        source_revision_sha: summary.source_revision_sha,
        source_content_hash: summary.source_content_hash,
        revision: summary.revision,
        created_at: summary.created_at,
        updated_at: summary.updated_at,
        entry_count: summary.entry_count,
        adopter_count: summary.adopter_count,
        my_adoption_id: summary.my_adoption_id,
        my_custom_cbl_list_id: summary.my_custom_cbl_list_id,
        my_resolved_entry_count: summary.my_resolved_entry_count,
        my_unresolved_reference_count: summary.my_unresolved_reference_count,
        entries: record
            .entries
            .iter()
            .map(|entry| GlobalCblDefinitionEntry {
                id: entry.id,
                position: entry.position,
                issue_id: entry.issue_id,
                my_issue_id: entry.my_issue_id,
                external_issue_identity_id: entry.external_issue_identity_id,
                is_checkpoint: entry.is_checkpoint,
                checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids.clone(),
                gate: entry.gate.clone(),
            })
            .collect(),
        unresolved_references: record
            .unresolved_references
            .iter()
            .map(unresolved_dto)
            .collect(),
        my_unresolved_references: record
            .my_unresolved_references
            .iter()
            .map(unresolved_dto)
            .collect(),
        authored_fields: crate::global_cbl::domain::AUTHORED_FIELDS
            .iter()
            .map(|field| (*field).to_string())
            .collect(),
        personal_fields: crate::global_cbl::domain::PERSONAL_FIELDS
            .iter()
            .map(|field| (*field).to_string())
            .collect(),
    }
}

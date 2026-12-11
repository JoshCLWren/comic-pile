import { defaultHttpClient, type HttpClient } from './httpClient'

export interface GlobalCblDefinitionEntry {
  id: number
  position: number
  issue_id: number | null
  external_issue_identity_id: number | null
  is_checkpoint: boolean
  checkpoint_target_issue_ids: number[]
  gate: string
}

/**
 * Durable evidence attached to a pending reference.
 *
 * Mirrors the `evidence_json` payload the service writes for a reference it
 * could not resolve (`scope` `adopter_participation` in
 * `native/roll-service/src/global_cbl/participation.rs`), so callers read a
 * concrete contract instead of an untyped dictionary.
 */
export interface GlobalCblUnresolvedReferenceEvidence {
  scope: string
  reason: string
  definition_entry_id: number | null
  definition_issue_id: number | null
  external_issue_identity_id: number | null
}

export interface GlobalCblUnresolvedReference {
  id: number
  definition_id: number
  custom_cbl_list_id: number | null
  position: number
  external_issue_identity_id: number | null
  external_series_identity_id: number | null
  series_name: string | null
  issue_number: string | null
  volume_year: number | null
  publication_year: number | null
  evidence: GlobalCblUnresolvedReferenceEvidence
}

export interface GlobalCblDefinitionSummary {
  id: number
  definition_key: string
  name: string
  description: string | null
  mode: string
  authority_user_id: number
  is_authority: boolean
  authority_custom_cbl_list_id: number | null
  source_cbl_source_list_id: number | null
  source_revision_sha: string | null
  source_content_hash: string | null
  revision: string
  created_at: string
  updated_at: string
  entry_count: number
  adopter_count: number
  my_adoption_id: number | null
  my_custom_cbl_list_id: number | null
  my_resolved_entry_count: number
  my_unresolved_reference_count: number
}

export interface GlobalCblDefinitionDetail extends GlobalCblDefinitionSummary {
  entries: GlobalCblDefinitionEntry[]
  unresolved_references: GlobalCblUnresolvedReference[]
  my_unresolved_references: GlobalCblUnresolvedReference[]
  authored_fields: string[]
  personal_fields: string[]
}

export interface GlobalCblDefinitionList {
  definitions: GlobalCblDefinitionSummary[]
  next_page_token: string | null
}

/** Query parameters for one bounded page of definition discovery. */
export interface GlobalCblDefinitionListParams {
  page_size?: number
  page_token?: string
}

export interface GlobalCblAdoption {
  definition_id: number
  adoption_id: number
  custom_cbl_list_id: number
  already_adopted: boolean
  participation: {
    id: number
    name: string
    description: string | null
    mode: string
    issue_count: number
    entries: Array<{
      id: number
      position: number
      issue_id: number
      thread_id: number
      series_name: string
      issue_number: string
      status: string
      is_checkpoint: boolean
      gate: string
      skipped: boolean
      checkpoint_target_issue_ids: number[]
    }>
  }
  my_unresolved_references: GlobalCblUnresolvedReference[]
}

export interface GlobalCblDefinitionWrite {
  expected_revision: string
  name?: string
  description?: string | null
  mode?: string
  entries?: Array<{
    external_issue_identity_id?: number | null
    issue_id?: number | null
    is_checkpoint?: boolean
    checkpoint_target_issue_ids?: number[]
    gate?: string
  }>
}

export interface GlobalCblDefinitionEdit {
  definition: GlobalCblDefinitionDetail
  propagated_adoption_count: number
}

export function createGlobalCblDefinitionsApi(client: HttpClient) {
  return {
    list: (params?: { pageSize?: number; pageToken?: string | null }) => {
      const queryParams: GlobalCblDefinitionListParams = {}
      if (params?.pageSize) queryParams.page_size = params.pageSize
      if (params?.pageToken) queryParams.page_token = params.pageToken
      return client.get<GlobalCblDefinitionList>('/v2/globalCblDefinitions', {
        params: queryParams,
      })
    },
    get: (definitionId: number) =>
      client.get<GlobalCblDefinitionDetail>(`/v2/globalCblDefinitions/${definitionId}`),
    adopt: (definitionId: number) =>
      client.post<GlobalCblAdoption>(`/v2/globalCblDefinitions/${definitionId}/adoptions`),
    removeAdoption: (definitionId: number, adoptionId: number) =>
      client.delete<void>(`/v2/globalCblDefinitions/${definitionId}/adoptions/${adoptionId}`),
    edit: (definitionId: number, payload: GlobalCblDefinitionWrite) =>
      client.patch<GlobalCblDefinitionEdit>(`/v2/globalCblDefinitions/${definitionId}`, payload),
  }
}

export const globalCblDefinitionsApi = createGlobalCblDefinitionsApi(defaultHttpClient())

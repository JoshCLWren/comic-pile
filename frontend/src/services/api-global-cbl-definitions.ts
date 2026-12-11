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
  evidence: Record<string, unknown>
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
    list: (params?: { pageSize?: number; pageToken?: string | null }) =>
      client.get<GlobalCblDefinitionList>('/v2/globalCblDefinitions', {
        params: {
          ...(params?.pageSize ? { page_size: params.pageSize } : {}),
          ...(params?.pageToken ? { page_token: params.pageToken } : {}),
        },
      }),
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

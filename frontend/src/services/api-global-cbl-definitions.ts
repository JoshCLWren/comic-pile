import { defaultHttpClient, type HttpClient } from './httpClient'
import { createNativeV2Client } from '../generated/nativeV2Client'
import type { components } from '../generated/openapi'

/** Shared definition summary with the caller's own adoption state (#6288). */
export type GlobalCblDefinitionSummary = components['schemas']['GlobalCblDefinitionSummary']
/** Shared definition detail: authored entries plus unresolved evidence (#6288). */
export type GlobalCblDefinitionDetail = components['schemas']['GlobalCblDefinitionDetail']
/** One bounded page of shared definitions. */
export type GlobalCblDefinitionList = components['schemas']['GlobalCblDefinitionList']
/** Trusted authored edit body; `expected_revision` fences a stale read (#6288). */
export type GlobalCblDefinitionWrite = components['schemas']['GlobalCblDefinitionWrite']
/** One authored entry in a shared definition edit. */
export type GlobalCblEntryWrite = components['schemas']['GlobalCblEntryWrite']
/** Result of adopting (or re-adopting) a shared definition without cloning it. */
export type GlobalCblAdoption = components['schemas']['GlobalCblAdoption']
/** Result of a trusted authored edit and its adoption propagation (#6288). */
export type GlobalCblDefinitionEdit = components['schemas']['GlobalCblDefinitionEdit']
/** One unresolved comic reference with its durable evidence (#6288). */
export type GlobalCblUnresolvedReference = components['schemas']['GlobalCblUnresolvedReference']

/**
 * Identity-level reconciliation and personal-state delta report for one shared
 * definition (#6293). Mirrors the v2 wire shape; the reconciliation route is not
 * part of the generated native client, so it is read through the shared client.
 */
export interface GlobalCblIdentitySequenceEntry {
  position: number
  identity_key: string
  external_issue_identity_id: number | null
  issue_id: number | null
  is_checkpoint: boolean
  checkpoint_target_issue_ids: number[]
  gate: string
}

export interface GlobalCblPersonalStateEntry {
  identity_key: string
  external_issue_identity_id: number | null
  mapped_issue_id: number | null
  read_marker: unknown
  rating: number | null
  queue: unknown
  dependencies: unknown
  exclusion: unknown
  effective_eligibility: string
}

export interface GlobalCblPersonalStateDelta {
  identity_key: string
  changed: boolean
  snapshot: GlobalCblPersonalStateEntry | null
  live: GlobalCblPersonalStateEntry | null
}

export interface GlobalCblDefinitionReconciliationReport {
  definition_id: number
  definition_key: string
  name: string
  mode: string
  authority_user_id: number
  authority_custom_cbl_list_id: number | null
  source_cbl_source_list_id: number | null
  source_revision_sha: string | null
  source_content_hash: string | null
  migrated_ordered_identity_sequence: GlobalCblIdentitySequenceEntry[]
  live_ordered_identity_sequence: GlobalCblIdentitySequenceEntry[]
  identity_sequence_changed: boolean
  conflicts: Array<{
    id: number
    definition_id: number
    losing_custom_cbl_list_id: number
    losing_entry_id: number | null
    external_issue_identity_id: number | null
    source_issue_id: number | null
    import_history_issue_id: number | null
    identity_key: string
    reason: string
    resolved_at: string | null
  }>
  missing_migrated_identity_keys: string[]
  unknown_live_identity_keys: string[]
  personal_state_deltas: GlobalCblPersonalStateDelta[]
  personal_state_changed: boolean
  personal_state_unchanged: boolean
}

export function createGlobalCblDefinitionsApi(client: HttpClient) {
  const nativeV2 = createNativeV2Client(client)
  return {
    /** One bounded page of shared definitions with the caller's adoption state. */
    list: (options?: { pageSize?: number; pageToken?: string | null }) =>
      nativeV2.listGlobalCblDefinitionsDocs({
        query: {
          page_size: options?.pageSize ?? undefined,
          page_token: options?.pageToken ?? undefined,
        },
      }),
    /** Full authored detail: entries, unresolved evidence, caller's pending references. */
    detail: (definitionId: number) =>
      nativeV2.getGlobalCblDefinitionDocs({ path: { definition_id: definitionId } }),
    /**
     * Trusted authored edit. `expected_revision` must match the revision last
     * read (409 `global_cbl_definition_revision_conflict` otherwise); only the
     * definition authority may edit (403 otherwise).
     */
    edit: (definitionId: number, body: GlobalCblDefinitionWrite) =>
      nativeV2.editGlobalCblDefinitionDocs({ path: { definition_id: definitionId }, body }),
    /** Adopt the shared definition without cloning it; idempotent per caller. */
    adopt: (definitionId: number) =>
      nativeV2.adoptGlobalCblDefinitionDocs({ path: { definition_id: definitionId } }),
    /** Remove only the caller's own adoption; the definition and other readers are untouched. */
    removeAdoption: (definitionId: number, adoptionId: number) =>
      nativeV2.removeGlobalCblAdoptionDocs({
        path: { definition_id: definitionId, adoption_id: adoptionId },
      }),
    /** Apply the caller's participation projection to one Reading Plan (#6290). */
    applyToPlan: (
      definitionId: number,
      adoptionId: number,
      planId: number,
      body: components['schemas']['GlobalCblParticipationApplyRequest'],
    ) =>
      nativeV2.applyGlobalCblParticipationDocs({
        path: { definition_id: definitionId, adoption_id: adoptionId, plan_id: planId },
        body,
      }),
    /** Identity-level reconciliation and personal-state delta report (#6293). */
    reconciliation: (definitionId: number) =>
      client.get<GlobalCblDefinitionReconciliationReport>(
        `/v2/globalCblDefinitions/${definitionId}/reconciliation`,
      ),
  }
}

export const globalCblDefinitionsApi = createGlobalCblDefinitionsApi(defaultHttpClient())

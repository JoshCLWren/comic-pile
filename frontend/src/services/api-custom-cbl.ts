import type { components } from '../generated/openapi'
export type ReadingListReader = components['schemas']['ReadingListReader']
export type SharedDefinition = components['schemas']['GlobalCblDefinitionDetail']
export type DefinitionWrite = components['schemas']['GlobalCblDefinitionWrite']
export type DefinitionSummary = components['schemas']['GlobalCblDefinitionSummary']
export type ReadingListSharedDefinition = components['schemas']['ReadingListSharedDefinition']
/** One opaque-cursor catalog page of shared definitions, including its next-page token. */
export type DefinitionSummaryPage = components['schemas']['GlobalCblDefinitionList']
type Overlaps = components['schemas']['OverlapDecisionSetResponse']
import {
  createNativeV2Client,
  type ReplacementCommitRequest as NativeReplacementCommitRequest,
  type ReplacementCommitResponse as NativeReplacementCommitResponse,
  type ReplacementPreviewRequest as NativeReplacementPreviewRequest,
  type ReplacementPreviewResponse as NativeReplacementPreviewResponse,
  type ReplacementUndoRequest as NativeReplacementUndoRequest,
  type ReplacementUndoResponse as NativeReplacementUndoResponse,
} from '../generated/nativeV2Client'
import { defaultHttpClient, type HttpClient } from './httpClient'
import type { ContinuityPlan } from './api-continuity-plans'
import { getApiErrorStatus } from '../utils/apiError'

/** Strict lists gate every entry on all earlier entries; loose lists only gate explicit intents. */
export type ReadingListMode = 'strict' | 'loose'

/** Positional intent for one member Issue in a Reading List. */
export type ReadingListGate = 'none' | 'hold' | 'after_previous'

export interface ReadingListEntryIntent {
  gate: ReadingListGate
  skipped: boolean
}

/** Named before/after stored requirements the reader must acknowledge before a semantic save. */
export interface ReadingListPredecessorChange {
  issue_id: number
  issue_name: string
  before_issue_ids: number[]
  before_issue_names: string[]
  after_issue_ids: number[]
  after_issue_names: string[]
}

/** One structured edge in a rejected cycle path. */
export interface ReadingListCycleEdge {
  source_issue_id: number
  source_issue_name?: string
  source_thread_id?: number
  target_issue_id: number
  target_issue_name?: string
  target_thread_id?: number
  origin: string | null
  prerequisite_origin: 'reader' | 'converted' | null
  provenance: string[]
}

export interface CustomCBLEntry {
  id: number
  position: number
  issue_id: number
  thread_id: number
  series_name: string
  issue_number: string
  status: string
  /** Alternate overall/story number when the list projection provides it (#4657). */
  issue_number_alias?: string | null
  /** Provider issue number from a confirmed identity when the list projection provides it (#4657). */
  provider_issue_number?: string | null
  is_checkpoint?: boolean
  checkpoint_target_issue_ids?: number[]
  gate: ReadingListGate
  skipped: boolean
}

export interface CustomCBLListItem {
  id: number
  name: string
  description: string | null
  mode: ReadingListMode
  issue_count: number
  updated_at: string
  /** Entries not skipped in this list; with `issue_count`, the progress total. */
  active_count?: number
  /** Active entries whose canonical issue status is read. */
  read_count?: number
  /** First five authored entry issue ids for the bounded index cover strip. */
  preview_issue_ids?: number[]
}

export interface CustomCBL extends CustomCBLListItem {
  user_id: number
  created_at: string
  entries: CustomCBLEntry[]
  predecessor_changes?: ReadingListPredecessorChange[]
  warnings?: string[]
  /** Monotonic version of this owner-scoped list; guards a later CBL commit. */
  list_version?: number
  /** Source fingerprint from the last committed CBL adoption (#4022). */
  source_revision_sha?: string | null
  source_content_hash?: string | null
  /** Committed checklist choices, restored when the CBL browser reopens. */
  selections?: unknown | null
  /** Reader-approved overlap answers, restored on reopen. */
  overlap_decisions?: unknown | null
}

export interface CustomCBLIssueSearchResult {
  issue_id: number
  thread_id: number
  series_name: string
  issue_number: string
  status: string
  cover_image_url?: string | null
}

export interface CustomCBLWrite {
  name: string
  description?: string | null
  mode?: ReadingListMode
  issue_ids: number[]
  entry_intents?: Record<number, ReadingListEntryIntent>
  checkpoint_issue_ids?: number[]
  checkpoint_targets?: Record<number, number[]>
  confirmed_predecessor_changes?: ReadingListPredecessorChange[]
  expected_updated_at?: string | null
}

export interface CustomCBLApplyResult extends ContinuityPlan {
  added_issue_ids: number[]
  skipped_existing_issue_ids: number[]
}

/**
 * Body for `POST /api/v2/reading-lists/{list_id}/replacements:preview`.
 *
 * The target list is never inferred from this body: it is the exact owned list
 * addressed by the URL path. The body carries only the globally shared CBL
 * source identity and the reader's series/per-entry overrides.
 */
export type ReplacementPreviewPayload = NativeReplacementPreviewRequest['body']

/** Read-only before/after review returned by the v2 replacement preview. */
export type ReplacementPreviewResult = NativeReplacementPreviewResponse

/**
 * Body for `POST /api/v2/reading-lists/{list_id}/replacements`.
 *
 * Carries source provenance (`source_list_id`, `content_hash`, `revision_sha`),
 * the preview's `expected_updated_at` guard, the exact reviewed `issue_ids`,
 * retained entry/overlap/series decisions, explicit manual-removal consent and
 * an idempotency key for safe retries.
 */
export type ReplacementCommitPayload = NativeReplacementCommitRequest['body']

/** Snapshot-bearing result of a transactional replacement commit. */
export type ReplacementCommitResult = NativeReplacementCommitResponse

/** Body for `POST /api/v2/reading-lists/{list_id}/replacements:undo`. */
export type ReplacementUndoPayload = NativeReplacementUndoRequest['body']

/** Result of an exact, list-only replacement Undo. */
export type ReplacementUndoResult = NativeReplacementUndoResponse

/**
 * Reversible token captured from a committed replacement, scoped to one exact
 * owned Reading List. `expectedUpdatedAt` is the version the commit wrote; the
 * server rejects a later edit instead of letting this snapshot overwrite it.
 */
export interface ReplacementUndoSnapshot {
  listId: number
  snapshotId: number
  expectedUpdatedAt: string
  sourceLabel: string
}

/**
 * Build the v2 Undo body for one committed replacement snapshot.
 *
 * The idempotency key is a stable function of that exact snapshot, so a retry
 * replays the original Undo response instead of attempting a second restore.
 */
export function buildReplacementUndoPayload(
  snapshot: ReplacementUndoSnapshot,
): ReplacementUndoPayload {
  return {
    snapshot_id: snapshot.snapshotId,
    expected_updated_at: snapshot.expectedUpdatedAt,
    idempotency_key: `undo-${snapshot.listId}-${snapshot.snapshotId}-${snapshot.expectedUpdatedAt}`,
  }
}

/** Gating intent retained for one entry when a replacement survives. */
export type ReplacementEntryIntent = components['schemas']['ReplacementEntryIntent']

/**
 * Build the custom-CBL service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every custom-CBL request.
 * @returns The custom CBL API bound to `client`.
 */
export function createCustomCBLApi(client: HttpClient) {
  const nativeV2 = createNativeV2Client(client)
  const definitions = '/v2/globalCblDefinitions'
  const overlaps = (id: number) => `/v2/reading-lists/${id}/overlap-decisions`
  return {
    overlaps: (id: number) => client.get<Overlaps>(overlaps(id)),
    saveOverlap: (id: number, data: components['schemas']['OverlapDecisionWrite']) => client.put<Overlaps>(overlaps(id), data),
    removeOverlap: (id: number, decision: number, version: string) => client.delete<Overlaps>(`${overlaps(id)}/${decision}`, { params: { expected_updated_at: version } }),
    definitions: (pageToken?: string) => client.get<components['schemas']['GlobalCblDefinitionList']>(definitions, {
      params: { page_size: 50, page_token: pageToken },
    }),
    definition: (id: number) => client.get<SharedDefinition>(`${definitions}/${id}`),
    sharedDefinitionForList: (listId: number) =>
      client.get<ReadingListSharedDefinition>(`/v2/reading-lists/${listId}/shared-definition`),
    editDefinition: (id: number, body: DefinitionWrite) =>
      client.patch<components['schemas']['GlobalCblDefinitionEdit']>(`${definitions}/${id}`, body),
    adopt: (id: number) => client.post<components['schemas']['GlobalCblAdoption']>(`${definitions}/${id}/adoptions`),
    removeAdoption: (id: number, adoption: number) => client.delete<void>(`${definitions}/${id}/adoptions/${adoption}`),
    getReader: (listId: number) => client.get<ReadingListReader>(`/v2/reading-lists/${listId}/reader`),
    list: () => client.get<CustomCBLListItem[]>('/v2/reading-lists'),
    get: (listId: number) => client.get<CustomCBL>(`/v2/reading-lists/${listId}`),
    create: (payload: CustomCBLWrite) => client.post<CustomCBL>('/v2/reading-lists', payload),
    update: (listId: number, payload: CustomCBLWrite) =>
      client.put<CustomCBL>(`/v2/reading-lists/${listId}`, payload),
    delete: (listId: number) => client.delete<void>(`/v2/reading-lists/${listId}`),
    /**
     * Batched, owner-scoped lookup of which requested threads appear in any
     * other reading list, scoped to the provided thread IDs.
     */
    checkThreadMemberships: (threadIds: number[], excludeListId?: number) => {
      const payload =
        excludeListId == null
          ? { thread_ids: threadIds }
          : { thread_ids: threadIds, exclude_list_id: excludeListId }
      return client.post<{ thread_ids: number[] }>('/v2/reading-lists/memberships:check', payload)
    },
    searchIssues: (query: string, limit = 30) =>
      client.get<CustomCBLIssueSearchResult[]>('/v2/reading-lists/issue-candidates', {
        params: { q: query, limit },
      }),
    apply: (listId: number, planId: number, laneId?: string | null) =>
      client.post<CustomCBLApplyResult>(
        `/v2/reading-lists/${listId}/reading-plans/${planId}/applications`,
        { lane_id: laneId ?? null },
      ),
    exportXml: (listId: number) =>
      client.get<string>(`/v2/reading-lists/${listId}/export`, { responseType: 'text' }),

    /**
     * Read-only replacement preview for one exact owned Reading List.
     *
     * The generated native v2 client owns the URL and wire contract.
     */
    replacementPreview: (listId: number, payload: ReplacementPreviewPayload) =>
      nativeV2.replacementPreview({ path: { list_id: listId }, body: payload }),

    /** Atomic, source-aware replacement commit guarded by the preview tokens. */
    replacementCommit: (listId: number, payload: ReplacementCommitPayload) =>
      nativeV2.replacementCommit({ path: { list_id: listId }, body: payload }),

    /** Latest durable Undo token for this list, or null when none is reversible. */
    replacementUndoSnapshot: async (listId: number): Promise<ReplacementUndoSnapshot | null> => {
      try {
        const snapshot = await nativeV2.replacementSnapshotLatest({ path: { list_id: listId } })
        return {
          listId,
          snapshotId: snapshot.snapshot_id,
          expectedUpdatedAt: snapshot.expected_updated_at,
          sourceLabel: snapshot.source_label,
        }
      } catch (error) {
        if (getApiErrorStatus(error) === 404) return null
        throw error
      }
    },

    /** List-only Undo of a committed replacement snapshot. */
    replacementUndo: (listId: number, payload: ReplacementUndoPayload) =>
      nativeV2.replacementUndo({ path: { list_id: listId }, body: payload }),
  }
}

export const customCBLApi = createCustomCBLApi(defaultHttpClient())

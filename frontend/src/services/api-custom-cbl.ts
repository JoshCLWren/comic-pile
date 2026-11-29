import type { components } from '../generated/openapi'
export type ReadingListReader = components['schemas']['ReadingListReader']
import { createNativeV2Client } from '../generated/nativeV2Client'
import type {
  ReplacementCommitResponse,
  ReplacementPreviewResponse,
  ReplacementUndoResponse,
} from '../generated/nativeV2Client'
import { defaultHttpClient, type HttpClient } from './httpClient'
import type { ContinuityPlan } from './api-continuity-plans'

export type {
  ReplacementCommitResponse,
  ReplacementPreviewResponse,
  ReplacementUndoResponse,
}

/** Per-entry stored intent carried into a transactional replacement. */
export type ReplacementEntryIntentPayload =
  components['schemas']['ReplacementEntryIntent']

/** Read-only preview of one explicitly targeted owned Reading List. */
export interface ReplacementPreviewPayload {
  source_list_id: number
  series_decisions?: Record<string, boolean>
  entry_decisions?: Record<string, boolean>
}

/**
 * Transactional replacement commit. The target is the URL path list ID; source
 * identity, reviewed membership and the preview's version token are sent
 * verbatim so the server can guard the write atomically.
 */
export interface ReplacementCommitPayload {
  source_list_id: number
  content_hash: string
  revision_sha: string
  expected_updated_at: string
  issue_ids: number[]
  entry_intents?: Record<string, ReplacementEntryIntentPayload> | null
  overlap_decisions?: unknown | null
  confirm_manual_removals?: boolean
  idempotency_key?: string | null
  series_decisions?: Record<string, boolean>
  entry_decisions?: Record<string, boolean>
}

/** List-only snapshot restore issued after a committed replacement. */
export interface ReplacementUndoPayload {
  expected_updated_at: string
  snapshot_id?: number | null
  idempotency_key?: string | null
}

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
 * Build the custom-CBL service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every custom-CBL request.
 * @returns The custom CBL API bound to `client`.
 */
export function createCustomCBLApi(client: HttpClient) {
  const nativeV2 = createNativeV2Client(client)
  return {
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
    /** Read-only, owner-scoped before/after review for one exact list ID. */
    previewReplacement: (listId: number, payload: ReplacementPreviewPayload) =>
      nativeV2.replacementPreview({ path: { list_id: listId }, body: payload }),
    /** Atomically commit the reviewed replacement and retain its Undo snapshot. */
    commitReplacement: (listId: number, payload: ReplacementCommitPayload) =>
      nativeV2.replacementCommit({ path: { list_id: listId }, body: payload }),
    /** Restore only the list state captured by the replacement snapshot. */
    undoReplacement: (listId: number, payload: ReplacementUndoPayload) =>
      nativeV2.replacementUndo({ path: { list_id: listId }, body: payload }),
  }
}

export const customCBLApi = createCustomCBLApi(defaultHttpClient())

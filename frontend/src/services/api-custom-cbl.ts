import type { components } from '../generated/openapi'
import { getApiErrorStatus } from '../utils/apiError'
import { isNumber, isObject } from '../utils/runtimeChecks'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

export type ReadingListReader = components['schemas']['ReadingListReader']
export type SharedDefinition = components['schemas']['GlobalCblDefinitionDetail']
export type DefinitionWrite = components['schemas']['GlobalCblDefinitionWrite']
export type DefinitionSummary = components['schemas']['GlobalCblDefinitionSummary']
export type ReadingListSharedDefinition = components['schemas']['ReadingListSharedDefinition']
/** One opaque-cursor catalog page of shared definitions, including its next-page token. */
export type DefinitionSummaryPage = components['schemas']['GlobalCblDefinitionList']
type Overlaps = components['schemas']['OverlapDecisionSetResponse']

/** Decode the entry ID in the API's untyped unresolved-reference evidence. */
export function unresolvedDefinitionEntryId(reference: components['schemas']['GlobalCblUnresolvedReference']): number | null {
  const { evidence } = reference
  if (!isObject(evidence)) return null
  const id = evidence.definition_entry_id
  return isNumber(id) && Number.isSafeInteger(id) && id > 0 ? id : null
}

/** Strict lists gate every entry on all earlier entries; loose lists only gate explicit intents. */
export type ReadingListMode = components['schemas']['ReadingList']['mode']

/** Positional intent for one member Issue in a Reading List. */
export type ReadingListGate = components['schemas']['ReadingListEntry']['gate']

export type ReadingListEntryIntent = components['schemas']['ReadingListEntryIntent']

/** Named before/after stored requirements the reader must acknowledge before a semantic save. */
export type ReadingListPredecessorChange = components['schemas']['CustomCBLPredecessorChange']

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

export type CustomCBLEntry = components['schemas']['ReadingListEntry'] & {
  /** Alternate overall/story number when the list projection provides it (#4657). */
  issue_number_alias?: string | null
  /** Provider issue number from a confirmed identity when the list projection provides it (#4657). */
  provider_issue_number?: string | null
}

export type CustomCBLListItem = components['schemas']['ReadingListSummary']

export type CustomCBL = components['schemas']['ReadingList'] & {
  predecessor_changes?: ReadingListPredecessorChange[]
}

export type CustomCBLIssueSearchResult = components['schemas']['CustomCBLIssueSearchResult']

/** Abandonment scope selector for `POST /api/v2/reading-lists/{list_id}/abandonment-previews` and `/abandonments` (#6746). */
export type AbandonmentMode = 'whole_list' | 'branch'

/** Request body for previewing or committing an abandonment of one Reading List. */
export type AbandonmentRequest = Omit<components['schemas']['AbandonmentRequest'], 'mode'> & {
  /** `whole_list` abandons every unread series in the list; `branch` starts at the selected anchor issue. */
  mode: AbandonmentMode
}

/** One shared commitment whose unread issues stay readable during an abandonment. */
export type AbandonmentSharedCommitment = components['schemas']['SharedCommitment']

/** One personal list affected by an abandonment. */
export type AbandonmentAffectedList = components['schemas']['AffectedList']

/** Previewed fate of one series inside an abandonment scope. */
export type AbandonmentSeriesPreview = components['schemas']['AbandonmentSeriesPreview']

/** Read-only, exact abandonment scope; feeds the compact confirmation. */
export type AbandonmentPreview = components['schemas']['AbandonmentPreview']

/** Durable abandonment operation, exactly reversible for future reading only. */
export type AbandonmentOperation = components['schemas']['AbandonmentOperation']

export type AbandonmentOperationList = components['schemas']['AbandonmentOperationList']

export type CustomCBLWrite = Omit<
  components['schemas']['ReadingListWrite'],
  'confirmed_predecessor_changes'
> & {
  confirmed_predecessor_changes?: ReadingListPredecessorChange[]
}

/**
 * Body for `POST /api/v2/reading-lists/{list_id}/replacements:preview`.
 *
 * The target list is never inferred from this body: it is the exact owned list
 * addressed by the URL path. The body carries only the globally shared CBL
 * source identity and the reader's series/per-entry overrides.
 */
export type ReplacementPreviewPayload = components['schemas']['ReplacementPreviewRequest']

/** Read-only before/after review returned by the v2 replacement preview. */
export type ReplacementPreviewResult = components['schemas']['ReplacementPreviewResponse']

/**
 * Body for `POST /api/v2/reading-lists/{list_id}/replacements`.
 *
 * Carries source provenance (`source_list_id`, `content_hash`, `revision_sha`),
 * the preview's `expected_updated_at` guard, the exact reviewed `issue_ids`,
 * retained entry/overlap/series decisions, explicit manual-removal consent and
 * an idempotency key for safe retries.
 */
export type ReplacementCommitPayload = components['schemas']['ReplacementCommitRequest']

/** Snapshot-bearing result of a transactional replacement commit. */
export type ReplacementCommitResult = components['schemas']['ReplacementCommitResponse']

/** Body for `POST /api/v2/reading-lists/{list_id}/replacements:undo`. */
export type ReplacementUndoPayload = components['schemas']['ReplacementUndoRequest']

/** Result of an exact, list-only replacement Undo. */
export type ReplacementUndoResult = components['schemas']['ReplacementUndoResponse']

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
  const definitions = '/api/v2/globalCblDefinitions'
  return {
    overlaps: (id: number) =>
      typedOperation(client, 'get', '/api/v2/reading-lists/{list_id}/overlap-decisions', {
        path: { list_id: id },
      }),
    saveOverlap: (id: number, data: components['schemas']['OverlapDecisionWrite']) =>
      typedOperation(client, 'put', '/api/v2/reading-lists/{list_id}/overlap-decisions', {
        path: { list_id: id },
        body: data,
      }),
    removeOverlap: (id: number, decision: number, version: string) =>
      typedOperation(
        client,
        'delete',
        '/api/v2/reading-lists/{list_id}/overlap-decisions/{decision_id}',
        {
          path: { list_id: id, decision_id: decision },
          query: { expected_updated_at: version },
        },
      ),
    definitions: (pageToken?: string, q?: string) =>
      typedOperation(client, 'get', definitions, {
        query: q
          ? { page_size: 50, page_token: pageToken, q }
          : { page_size: 50, page_token: pageToken },
      }),
    definition: (id: number) =>
      typedOperation(client, 'get', '/api/v2/globalCblDefinitions/{definition_id}', {
        path: { definition_id: id },
      }),
    sharedDefinitionForList: (listId: number) =>
      typedOperation(client, 'get', '/api/v2/reading-lists/{list_id}/sharedDefinition', {
        path: { list_id: listId },
      }),
    editDefinition: (id: number, body: DefinitionWrite) =>
      typedOperation(client, 'patch', '/api/v2/globalCblDefinitions/{definition_id}', {
        path: { definition_id: id },
        body,
      }),
    adopt: (id: number) =>
      typedOperation(client, 'post', '/api/v2/globalCblDefinitions/{definition_id}/adoptions', {
        path: { definition_id: id },
      }),
    removeAdoption: (id: number, adoption: number) =>
      typedOperation(
        client,
        'delete',
        '/api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}',
        { path: { definition_id: id, adoption_id: adoption } },
      ),
    getReader: (listId: number) =>
      typedOperation(client, 'get', '/api/v2/reading-lists/{list_id}/reader', {
        path: { list_id: listId },
      }),
    list: () => typedOperation(client, 'get', '/api/v2/reading-lists'),
    get: (listId: number) =>
      typedOperation(client, 'get', '/api/v2/reading-lists/{list_id}', {
        path: { list_id: listId },
      }),
    create: (payload: CustomCBLWrite) =>
      typedOperation(client, 'post', '/api/v2/reading-lists', { body: payload }),
    update: (listId: number, payload: CustomCBLWrite) =>
      typedOperation(client, 'put', '/api/v2/reading-lists/{list_id}', {
        path: { list_id: listId },
        body: payload,
      }),
    delete: (listId: number) =>
      typedOperation(client, 'delete', '/api/v2/reading-lists/{list_id}', {
        path: { list_id: listId },
      }),
    /**
     * Batched, owner-scoped lookup of which requested threads appear in any
     * other reading list, scoped to the provided thread IDs.
     */
    checkThreadMemberships: (threadIds: number[], excludeListId?: number) => {
      const payload =
        excludeListId == null
          ? { thread_ids: threadIds }
          : { thread_ids: threadIds, exclude_list_id: excludeListId }
      return typedOperation(client, 'post', '/api/v2/reading-lists/memberships:check', {
        body: payload,
      })
    },
    searchIssues: (query: string, limit = 30) =>
      typedOperation(client, 'get', '/api/v2/reading-lists/issue-candidates', {
        query: { q: query, limit },
      }),
    exportXml: (listId: number) =>
      typedOperation(client, 'get', '/api/v2/reading-lists/{list_id}/export', {
        path: { list_id: listId },
        config: { responseType: 'text' },
      }),

    /**
     * Read-only replacement preview for one exact owned Reading List.
     */
    replacementPreview: (listId: number, payload: ReplacementPreviewPayload) =>
      typedOperation(client, 'post', '/api/v2/reading-lists/{list_id}/replacements:preview', {
        path: { list_id: listId },
        body: payload,
      }),

    /** Atomic, source-aware replacement commit guarded by the preview tokens. */
    replacementCommit: (listId: number, payload: ReplacementCommitPayload) =>
      typedOperation(client, 'post', '/api/v2/reading-lists/{list_id}/replacements', {
        path: { list_id: listId },
        body: payload,
      }),

    /** Latest durable Undo token for this list, or null when none is reversible. */
    replacementUndoSnapshot: async (listId: number): Promise<ReplacementUndoSnapshot | null> => {
      try {
        const snapshot = await typedOperation(
          client,
          'get',
          '/api/v2/reading-lists/{list_id}/replacement-snapshots/latest',
          { path: { list_id: listId } },
        )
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
      typedOperation(client, 'post', '/api/v2/reading-lists/{list_id}/replacements:undo', {
        path: { list_id: listId },
        body: payload,
      }),

    /**
     * Read-only, exact abandonment scope for one owned Reading List. Side-effect
     * free: names affected series, unread issues, overlapping personal lists and
     * shared commitments to feed the compact confirmation.
     */
    previewAbandonment: (listId: number, payload: AbandonmentRequest) =>
      typedOperation(client, 'post', '/api/v2/reading-lists/{list_id}/abandonment-previews', {
        path: { list_id: listId },
        body: payload,
      }),

    /** One reader-locked, atomic abandonment commit, exactly reversible. */
    commitAbandonment: (listId: number, payload: AbandonmentRequest) =>
      typedOperation(client, 'post', '/api/v2/reading-lists/{list_id}/abandonments', {
        path: { list_id: listId },
        body: payload,
      }),

    /** Abandonment operations for one list, newest first. */
    listAbandonments: (listId: number) =>
      typedOperation(client, 'get', '/api/v2/reading-lists/{list_id}/abandonments', {
        path: { list_id: listId },
      }),

    /** Restores one abandonment's future reading participation (idempotent). */
    restoreAbandonment: (listId: number, operationId: number) =>
      typedOperation(
        client,
        'delete',
        '/api/v2/reading-lists/{list_id}/abandonments/{operation_id}',
        { path: { list_id: listId, operation_id: operationId } },
      ),
  }
}

export const customCBLApi = createCustomCBLApi(defaultHttpClient())

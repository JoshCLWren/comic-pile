import { useMemo } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import type { ReplaceEntry, ReplacementConfirmIntent } from '../components/cblReplaceReviewModel'
import { queryKeys } from '../query/queryKeys'
import {
  customCBLApi,
  type CustomCBL,
  type ReplacementPreviewResult,
  type ReplacementUndoAvailability,
  type ReplacementUndoSnapshot,
} from '../services/api-custom-cbl'
import { buildReplacementCommitPayload } from '../utils/readingListReplacementCommit'

/**
 * Server preview for one exact owned Reading List and one global CBL source.
 *
 * The result carries the version and source tokens the later commit sends back,
 * so staleness is decided by the server's atomic guard rather than the client.
 * It is never cached: a token must come from the review the reader is looking at.
 *
 * @param listId - Exact owned Reading List ID.
 * @param sourceListId - Chosen global CBL source ID, or null before a choice.
 * @returns The query holding the guard tokens.
 */
export function useReplacementPreview(listId: number | null, sourceListId: number | null) {
  return useQuery({
    queryKey:
      listId !== null && sourceListId !== null
        ? queryKeys.customCBLs.replacementPreview(listId, sourceListId)
        : queryKeys.customCBLs.replacementPreview(0, 0),
    queryFn: () => {
      if (listId === null || sourceListId === null) {
        throw new Error('Choose a Reading List and a CBL source first.')
      }
      return customCBLApi.replacementPreview(listId, {
        source_list_id: sourceListId,
        series_decisions: {},
        entry_decisions: {},
      })
    },
    enabled: listId !== null && sourceListId !== null,
    staleTime: 0,
    gcTime: 0,
  })
}

/**
 * Server-owned availability of one exact list's replacement Undo.
 *
 * The committed snapshot lives in the server snapshot table, so reading it back
 * is what keeps Undo available after a navigation or a full page reload (#6333).
 *
 * @param listId - Exact owned Reading List ID, or null before one is selected.
 * @returns The mapped Undo snapshot, or null when the server offers none.
 */
export function useReplacementUndoAvailability(
  listId: number | null,
): ReplacementUndoSnapshot | null {
  const query = useQuery<ReplacementUndoAvailability | null>({
    queryKey:
      listId !== null
        ? queryKeys.customCBLs.replacementUndoAvailability(listId)
        : queryKeys.customCBLs.replacementUndoAvailability(0),
    queryFn: () => {
      if (listId === null) throw new Error('Choose a Reading List first.')
      return customCBLApi.replacementUndoAvailability(listId)
    },
    enabled: listId !== null,
    staleTime: 30_000,
    gcTime: 5 * 60_000,
  })
  return useMemo(() => {
    if (listId === null || !query.data) return null
    return {
      listId,
      snapshotId: query.data.snapshot_id,
      expectedUpdatedAt: query.data.expected_updated_at,
      sourceLabel: query.data.source_label,
    }
  }, [listId, query.data])
}

/** One reviewed replacement ready to commit. */
export interface ReplacementCommitRequest {
  list: CustomCBL
  preview: ReplacementPreviewResult
  sourceListId: number
  sourceLabel: string
  intent: ReplacementConfirmIntent
  reviewedEntries: ReplaceEntry[]
}

/** Result of a committed replacement plus the data the editor needs afterwards. */
export interface ReplacementCommitOutcome {
  saved: CustomCBL
  /** Server snapshot token for the editor's list-only Undo. */
  undo: ReplacementUndoSnapshot
  sourceLabel: string
}

/**
 * Commit a reviewed replacement through the transactional v2 endpoint.
 *
 * The write is one server transaction guarded by the preview's version and
 * source tokens and an idempotency key derived from the reviewed commit, so a
 * retry or concurrent double submit cannot write twice. The reloaded list is
 * returned so the editor reflects exactly what the server stored.
 *
 * @param onCommitted - Receives the reloaded list after a successful commit.
 * @param onFailed - Receives the failure for reader-facing handling.
 * @returns The commit mutation.
 */
export function useReplacementCommit(
  onCommitted: (outcome: ReplacementCommitOutcome) => Promise<void> | void,
  onFailed: (error: unknown) => void,
) {
  return useMutation({
    mutationFn: async (request: ReplacementCommitRequest): Promise<ReplacementCommitOutcome> => {
      const { list } = request
      const committed = await customCBLApi.replacementCommit(
        list.id,
        buildReplacementCommitPayload({
          list,
          preview: request.preview,
          sourceListId: request.sourceListId,
          intent: request.intent,
          reviewedEntries: request.reviewedEntries,
        }),
      )
      const saved = await customCBLApi.get(list.id)
      const undo: ReplacementUndoSnapshot = {
        listId: list.id,
        snapshotId: committed.snapshot_id,
        expectedUpdatedAt: committed.updated_at,
        sourceLabel: request.sourceLabel,
      }
      return { saved, undo, sourceLabel: request.sourceLabel }
    },
    onSuccess: onCommitted,
    onError: onFailed,
  })
}

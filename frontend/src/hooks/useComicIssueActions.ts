import { useContext, useLayoutEffect, useRef } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { applyIssueCardMutation } from '../query/cacheEffects'
import { AuthContext } from '../contexts/AuthContext'
import { clearRollPendingSelectionForIssue, type RollPendingUserId } from '../state/rollPendingSelection'
import {
  issueCardsApi,
  newDirectIssueKey,
  type IssueReadRateResponse,
} from '../services/issueCardsApi'

/** One direct manual action against an exact owned issue. */
export interface ComicIssueActionInput {
  /** Explicit new status. Omit for a rating-only correction. */
  status?: 'read' | 'unread'
  /** Effective rating in 0.5-point steps. Omit to keep the stored rating. */
  rating?: number
  /** Alternate overall/story number (#4652). Omit to leave unchanged. */
  issueNumberAlias?: string | null
  /** True when issueNumberAlias is intentionally set/cleared. */
  issueNumberAliasProvided?: boolean
}

/**
 * One shared direct-issue write path for every manual action (#4444).
 *
 * Read now, Rate / Mark read, Edit rating and Mark unread all go to the same
 * authenticated native command with `source: 'direct'` — never the Roll
 * pending-selection flow, never an eligibility gate. Each intent owns an
 * idempotency key: a retry of the same unanswered intent replays its key so
 * the server returns the original receipt instead of writing a second event.
 *
 * A committed read or rating of the exact issue the reader rolled also clears
 * the browser-owned Roll pending selection (#6493), so the Roll page stops
 * offering it and the Queue clears the same selection (#6494). Marking unread
 * and alias corrections are not reads, so they leave the selection alone, and
 * reading any other issue never clears it — the store compares the exact id.
 *
 * @param issueId - Canonical owned issue id to mutate.
 * @param options.onMutated - Called after a committed mutation reconciles caches.
 * @returns Direct issue mutation helpers and state.
 */
export function useComicIssueActions(
  issueId: number,
  options?: { onMutated?: (response: IssueReadRateResponse) => void },
) {
  const client = useQueryClient()
  const auth = useContext(AuthContext)
  // The browser-owned pending selection is partitioned by the signed-in user's
  // id, the same identity the Roll page and the Queue read and write through.
  // Auth is settled before any reading surface is usable, so the pre-auth
  // fallback partition is never the one holding a real selection.
  const pendingUserId: RollPendingUserId = auth?.user?.id ?? null
  const onMutatedRef = useRef(options?.onMutated)
  useLayoutEffect(() => {
    onMutatedRef.current = options?.onMutated
  }, [options?.onMutated])
  // One in-flight intent per card; kept across the await so Cancel-then-retry
  // reuses the key while a different payload starts a fresh intent.
  const unresolvedRef = useRef<{
    status?: 'read' | 'unread'
    rating?: number
    issueNumberAlias?: string | null
    issueNumberAliasProvided?: boolean
    key: string
  } | null>(null)

  const mutation = useMutation({
    mutationFn: (input: ComicIssueActionInput) => {
      const previous = unresolvedRef.current
      const key =
        previous
        && previous.status === input.status
        && previous.rating === input.rating
        && previous.issueNumberAliasProvided === input.issueNumberAliasProvided
        && previous.issueNumberAlias === input.issueNumberAlias
          ? previous.key
          : newDirectIssueKey()
      unresolvedRef.current = {
        status: input.status,
        rating: input.rating,
        issueNumberAlias: input.issueNumberAlias,
        issueNumberAliasProvided: input.issueNumberAliasProvided,
        key,
      }
      return issueCardsApi.patchIssue(issueId, {
        status: input.status,
        rating: input.rating,
        issueNumberAlias: input.issueNumberAlias,
        issueNumberAliasProvided: input.issueNumberAliasProvided,
        idempotencyKey: key,
      })
    },
    onSuccess: async (response: IssueReadRateResponse, variables: ComicIssueActionInput) => {
      unresolvedRef.current = null
      await applyIssueCardMutation(client, response)
      // Only a committed read or rating clears the browser-owned pending
      // selection, and only when the reader read the exact issue they rolled
      // (#6493). A failed write never reaches this callback, so it keeps the
      // selection; mark-unread and alias corrections are not reads either.
      if (variables.status === 'read' || variables.rating != null) {
        clearRollPendingSelectionForIssue(pendingUserId, response.issue.issue_id)
      }
      onMutatedRef.current?.(response)
    },
    onError: () => {
      // Keep the key: an ambiguous network outcome may have applied server-side,
      // and the retry must replay the same intent.
    },
  })

  return {
    mutation,
    isPending: mutation.isPending,
    isError: mutation.isError,
    error: mutation.error,
    reset: mutation.reset,
    /** Mark the exact issue read and save the rating in one direct write. */
    markReadAndRate: (rating: number) => mutation.mutateAsync({ status: 'read', rating }),
    /** Correct the rating alone; read state is left untouched. */
    updateRating: (rating: number) => mutation.mutateAsync({ rating }),
    /** Mark the exact issue unread (explicit correction, not a reopen). */
    markUnread: () => mutation.mutateAsync({ status: 'unread' }),
    /** Set or clear the alternate overall/story number (#4652). */
    updateIssueNumberAlias: (alias: string | null) =>
      mutation.mutateAsync({ issueNumberAlias: alias, issueNumberAliasProvided: true }),
  }
}

export type UseComicIssueActions = ReturnType<typeof useComicIssueActions>

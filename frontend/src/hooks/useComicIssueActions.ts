import { useLayoutEffect, useRef } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { applyIssueCardMutation } from '../query/cacheEffects'
import {
  issueCardsApi,
  newDirectIssueKey,
  type IssueReadRateResponse,
} from '../services/issueCardsApi'
import {
  clearRollPendingSelection,
  useOptionalAuthUserId,
} from '../state/rollPendingSelection'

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
 * @param issueId - Canonical owned issue id to mutate.
 * @param options.onMutated - Called after a committed mutation reconciles caches.
 * @returns Direct issue mutation helpers and state.
 */
export function useComicIssueActions(
  issueId: number,
  options?: { onMutated?: (response: IssueReadRateResponse) => void },
) {
  const client = useQueryClient()
  const userId = useOptionalAuthUserId()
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
    onSuccess: async (response, input) => {
      unresolvedRef.current = null
      // A successful direct read/rating of the exact pending issue clears
      // the browser-owned Roll selection (#6493/#6494); corrections that
      // only change an alias, or mark-read of an unrelated issue, keep it.
      if (input.status === 'read' || input.rating != null) {
        clearRollPendingSelection(userId, {
          threadId: response.issue?.thread_id ?? null,
          issueId: response.issue?.issue_id ?? issueId,
        })
      }
      await applyIssueCardMutation(client, response)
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

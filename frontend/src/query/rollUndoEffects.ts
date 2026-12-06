import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'
import type { RollBootstrapResponse } from '../types/rollBootstrap'

/**
 * Publish the Roll state an undone rating leaves behind before the refresh
 * lands (#6026).
 *
 * The rating's below-threshold browser snooze is removed from the cookie by the
 * undo handler, but the rendered Snoozed shelf, its count and the d20 offset
 * badge all read the bootstrap projection. Waiting for the invalidation refetch
 * leaves those stale for a whole round trip (and indefinitely when that refresh
 * fails), so the cached projection is corrected immediately:
 *
 * - the undone series leaves `snoozed_threads` and `snoozed_thread_ids`;
 * - `snoozed_count` follows the remaining ids (or decrements once for a legacy
 *   response without the complete id list);
 * - the session `last_read` projection is cleared because the rating it named
 *   no longer exists.
 *
 * The caller still invalidates the bootstrap afterwards, so the next read
 * reconciles with the server and this optimistic view can never outlive it.
 *
 * @param client - The app QueryClient.
 * @param threadId - Series whose rating was undone and whose snooze was lifted.
 */
export function applyUndoneRollRating(client: QueryClient, threadId: number): void {
  client.setQueryData<RollBootstrapResponse | null>(
    queryKeys.roll.bootstrap(),
    (current) => {
      if (!current) return current

      const snoozedThreads = current.snoozed_threads ?? []
      const snoozedIds = current.snoozed_thread_ids
      const wasDisplayed = snoozedThreads.some((thread) => thread.id === threadId)
      const wasListed = snoozedIds?.includes(threadId) ?? false
      const nextThreads = snoozedThreads.filter((thread) => thread.id !== threadId)
      const nextIds = snoozedIds?.filter((id) => id !== threadId)
      const nextCount = nextIds
        ? nextIds.length
        : Math.max(0, current.snoozed_count - (wasDisplayed ? 1 : 0))

      const next = {
        ...current,
        last_read: null,
        snoozed_threads: nextThreads,
        snoozed_count: wasDisplayed || wasListed ? nextCount : current.snoozed_count,
      }
      if (nextIds) next.snoozed_thread_ids = nextIds
      return next
    },
  )
}

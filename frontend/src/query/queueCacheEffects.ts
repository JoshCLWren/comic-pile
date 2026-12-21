import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'
import { invalidatePotentialDuplicates } from './threadCacheEffects'

/**
 * Queue cache effects (#7422). Moved out of the central cacheEffects.ts so
 * Queue changes edit only this file; behaviour, keys and invalidation scope
 * are unchanged.
 */

export async function invalidateAfterQueueMovement(client: QueryClient): Promise<void> {
  // The queue list reset, active-count, scoped Roll, and excluded-view refreshes
  // are issued together so callers can await one settled pass.
  await Promise.all([
    // Reset (not invalidate) the paginated Queue loader: re-fetching already
    // loaded pages through their pre-mutation cursors can duplicate or skip
    // rows after ordering shifts (#933). Resetting drops every loaded page so
    // each active list re-requests exactly one bounded first page.
    client.resetQueries({ queryKey: queryKeys.queue.pages() }),
    client.invalidateQueries({
      queryKey: queryKeys.queue.activeCount(),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.dieState(),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
    // Exclude/restore move a series across the active-queue boundary without
    // deleting it (#3807), so the excluded library view is a fourth surface
    // that changes membership. Reset it the same way the Queue list resets:
    // a cached page still lists a series on the wrong side of the boundary.
    client.resetQueries({ queryKey: queryKeys.excluded.pages() }),
    // Container-level bulk actions derive removable/restorable members from a
    // scoped excluded-member-status query; refresh it with the boundary change.
    client.invalidateQueries({ queryKey: queryKeys.excluded.memberStatusAll() }),
  ])
}

/**
 * Invalidate all Queue-affecting queries after a mutation that changes queue
 * ordering or membership (create, delete, reposition, shuffle, snooze,
 * unsnooze, reactivate, exclude, restore). TanStack Query refetches invalidated
 * queries automatically — callers must not also call `refetch()`.
 *
 * A create or delete also changes which existing editions the Add Series and
 * Edit/Rename forms should warn about (#3612), so the advisory duplicate
 * answers are refreshed in the same pass.
 */
export async function invalidateAfterQueueMutation(client: QueryClient): Promise<void> {
  await Promise.all([
    invalidateAfterQueueMovement(client),
    invalidatePotentialDuplicates(client),
  ])
}

/**
 * Reconcile the Queue, Roll and one series' Thread views after that series
 * crosses the active/excluded boundary (stop, resume or restore, #7726).
 * The Thread detail and summary refresh so a series page changes between
 * Stop reading and Resume reading without a reload.
 */
export async function invalidateAfterQueueMembershipChange(
  client: QueryClient,
  threadId?: number,
): Promise<void> {
  await Promise.all([
    invalidateAfterQueueMutation(client),
    ...(threadId == null
      ? []
      : [
          client.invalidateQueries({ queryKey: queryKeys.thread.detail(threadId), exact: true }),
          client.invalidateQueries({ queryKey: queryKeys.thread.summary(threadId), exact: true }),
        ]),
  ])
}

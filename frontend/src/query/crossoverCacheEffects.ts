import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Crossover cache effects (#6897). Moved out of the central
 * cacheEffects.ts so crossover changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/**
 * Invalidate crossover group caches after a mutation that changes group
 * membership or metadata (create, rename, delete, addMember, addIssueRange,
 * removeMember). The list query is invalidated so the CrossoversPage refetches
 * the full group list with updated membership counts.
 */
export async function invalidateAfterCrossoverMutation(
  client: QueryClient,
): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.crossover.all })
}

/**
 * Refresh the batched crossover-membership lookup for a specific thread set.
 * Used to retry a failed overlap check without invalidating unrelated caches.
 */
export async function invalidateCrossoverGroupsForThreads(
  client: QueryClient,
  threadIds: number[],
): Promise<void> {
  if (threadIds.length === 0) return
  await client.invalidateQueries({
    queryKey: queryKeys.crossover.groups(threadIds),
  })
}
import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Dependencies cache effects (#7422). Moved out of the central cacheEffects.ts
 * so dependency and reading-boundary changes edit only this file; behaviour,
 * keys and invalidation scope are unchanged.
 */

/** Remember the deployment-wide boundary authority for later route loads. */
export function recordReadingBoundaryEvaluator(
  client: QueryClient,
  evaluator: 'enabled' | 'unavailable',
): void {
  client.setQueryData(queryKeys.dependencies.readingBoundaryEvaluator(), evaluator)
}

/**
 * Refresh the retained data a DependencyBuilder change can affect: the thread
 * detail/summary, dependencies, reading orders, current
 * session, and queue pages. Replaces the previous one-off thread refetch in the
 * thread detail view.
 */
export async function invalidateAfterDependencyChange(
  client: QueryClient,
  threadId: number,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    client.invalidateQueries({ queryKey: queryKeys.thread.detail(threadId), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.thread.summary(threadId), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.readingOrders.forThread(threadId) }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
    client.invalidateQueries({ queryKey: queryKeys.roll.all }),
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
  ])
}

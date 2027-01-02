import type { QueryClient } from '@tanstack/react-query'
import { versionDecidesAreas } from './libraryVersionFreshness'
import { queryKeys } from './queryKeys'
import { forgetReaderCache } from './readerCachePersistence'

/**
 * Session cache effects (#7422). Moved out of the central cacheEffects.ts so
 * session and resume-recovery changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/** Remove session-owned data and cancel queries before another account can read it.
 * QueryClient.clear destroys active queries (including pending retryers) and
 * removes mutation records without refetching authenticated endpoints.
 */
export function clearSessionCache(client: QueryClient): void {
  client.clear()
  forgetReaderCache()
}

/**
 * Refresh the minimal auth-resume set after a bfcache/visibility resume
 * recovery (`ResumeRecovery`, #2582). Scoped to the retained resume
 * resources — scoped Roll and queue pages — so recovery reconciles data
 * without the unscoped `invalidateQueries()` blast that used to churn
 * deferred layout underneath an in-progress scroll restore.
 */
export async function invalidateAfterResumeRecovery(client: QueryClient): Promise<void> {
  // The library version check that runs on the same return reloads these only
  // if they moved (#8409).
  const areas = versionDecidesAreas()
    ? []
    : [
        client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
        client.invalidateQueries({ queryKey: queryKeys.queue.activeCount(), exact: true }),
        client.resetQueries({ queryKey: queryKeys.completed.pages() }),
        client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
      ]
  await Promise.all([
    ...areas,
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
    client.resetQueries({ queryKey: queryKeys.excluded.pages() }),
    client.invalidateQueries({ queryKey: queryKeys.activity.all }),
    // Reader Stats is derived from the same completed reads as History.
    client.invalidateQueries({ queryKey: queryKeys.readerStats.all }),
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    // Open issue cards/thread views must not keep stale read/rating state
    // after resume recovery across tabs (#5264).
    client.invalidateQueries({ queryKey: queryKeys.issueCards.all }),
    client.invalidateQueries({ queryKey: queryKeys.thread.all }),
  ])
}

/**
 * Invalidate all queries affected by session recovery in ResumeRecovery.
 * Replaces the blanket `invalidateQueries()` call with targeted invalidation.
 */
export async function invalidateSessionRecoveryCache(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
  ])
}

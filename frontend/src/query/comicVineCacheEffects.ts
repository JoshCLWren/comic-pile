import { refreshIssueAffinity } from './affinityCacheEffects'
import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'
import { COMICVINE_DETAIL_PREFIX } from './comicVineDetailCache'
import { isObject } from '../utils/runtimeChecks'
import { invalidateIssueCards } from './issueCardsCacheEffects'

/**
 * ComicVine cache effects (#6897). Moved out of the central
 * cacheEffects.ts so comicVine changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/**
 * Invalidate only the `comicVine.issueIntelligence(issueId)` cache bucket after
 * a ComicVine identity correction/replacement so the rating view refetches the
 * freshly confirmed issue metadata without clearing unrelated caches.
 */
export async function invalidateComicVineIssueIntelligence(
  client: QueryClient,
  issueId: number,
): Promise<void> {
  await client.invalidateQueries({
    queryKey: queryKeys.comicVine.issueIntelligence(issueId),
    exact: true,
  })
}

/**
 * Drop provider details for an issue whose mapping was removed, then refetch.
 * Clearing first prevents stale cover/creator data from surviving a failed
 * post-removal refresh.
 */
export async function clearComicVineIssueIntelligence(
  client: QueryClient,
  issueId: number,
): Promise<void> {
  const filter = { queryKey: queryKeys.comicVine.issueIntelligence(issueId), exact: true }
  // Active queries are not removed by removeQueries. Cancel the old identity's
  // request before clearing its data, then refetch the same owned-issue key so
  // a late response cannot restore stale cover or creator credits (#5695).
  await client.cancelQueries(filter)
  client.setQueryData(filter.queryKey, null)
  await client.invalidateQueries(filter)
}

/**
 * Invalidate the `comicVine.issueIntelligence(issueId)` cache bucket for every
 * issue a series-mapping commit confirmed. The sibling mapping offer confirms
 * several issues in one request, so each confirmed issue needs its own bucket
 * invalidated without clearing unrelated caches.
 */
export async function invalidateComicVineIssueIntelligenceMany(
  client: QueryClient,
  issueIds: readonly number[],
): Promise<void> {
  await Promise.all(issueIds.map((issueId) => invalidateComicVineIssueIntelligence(client, issueId)))
}

/**
 * Drop identity-bound provider details before refetching every issue a series
 * mapping commit confirmed. Keeping a previous identity's cached creators or
 * cover visible during the refetch would show the wrong data for an unchanged
 * canonical Issue (#5695).
 */
export async function clearComicVineIssueIntelligenceMany(
  client: QueryClient,
  issueIds: readonly number[],
): Promise<void> {
  await Promise.all(issueIds.map((issueId) => clearComicVineIssueIntelligence(client, issueId)))
}

/**
 * Mark every issue detail stale after a write that may rewrite shared ComicVine
 * facts, so that a copy kept for days is read again when next shown (#8412).
 * Nothing is refetched now, and stale entries are not written back to storage.
 */
export async function invalidateComicVineDetails(client: QueryClient): Promise<void> {
  await client.invalidateQueries({ queryKey: COMICVINE_DETAIL_PREFIX, refetchType: 'none' })
}

/**
 * Reconcile the projections an exact ComicVine hydration rewrites: batched
 * issue cards (confirmed cover), per-thread creator credits, and Queue pages
 * whose maintenance counts/filtered membership derive from the same cover
 * (#6666) — without the Queue pass a repaired row would linger in Missing
 * covers until an unrelated refetch. The ambient creator showcase samples the
 * same stored covers and creator attribution, so it is refreshed here too
 * (#6267). The scoped issue-intelligence read is refetched by the hydration
 * owner directly; the other stored details are only marked stale (#8412).
 */
export async function invalidateComicVineHydrationProjections(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    invalidateComicVineDetails(client),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    invalidateIssueCards(client),
    client.invalidateQueries({ queryKey: queryKeys.thread.all }),
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
    // The ambient cover gallery samples stored provider covers, so a repaired
    // or removed cover must invalidate it too instead of surviving the
    // session-long showcase cache (#6267).
    client.invalidateQueries({ queryKey: queryKeys.creators.showcase(), exact: true }),
  ])
}

/**
 * Invalidate the `comicVine.issueIdentity(issueId)` cache bucket after an
 * identity confirm/replace/remove so every card for the same canonical Issue
 * re-reads the new mapping state without a full-page refresh.
 */
export async function invalidateComicVineIssueIdentity(
  client: QueryClient,
  issueId: number,
): Promise<void> {
  await client.invalidateQueries({
    queryKey: queryKeys.comicVine.issueIdentity(issueId),
    exact: true,
  })
}

/**
 * Update the cached `image_url` for an issue's ComicVine intelligence in-place
 * so the newly selected cover renders immediately after a correction. The
 * subsequent invalidation/refetch confirms the optimistic value from the server.
 */
export function applyComicVineCorrectionOptimistically(
  client: QueryClient,
  issueId: number,
  imageUrl: string | null,
): void {
  if (imageUrl === undefined) return
  client.setQueryData(queryKeys.comicVine.issueIntelligence(issueId), (old: unknown) => {
    if (!old || !isObject(old)) {
      // SAFETY: non-object cache values are intentionally discarded unchanged; the never widen preserves the cache value type.
      return old as never
    }
    // SAFETY: isObject(old) above narrows the cache value to a record shape that supports the 'in' probe.
    const record = old as Record<string, string | null>
    if (!('image_url' in record)) {
      // SAFETY: the 'in' check above confirms the record already has the image_url key before reading it.
      return old as never
    }
    // SAFETY: isObject(old) and the 'in' probe guarantee the spread source is an assignable object.
    return { ...(old as object), image_url: imageUrl } as never
  })
}

/**
 * Drop the cached "is this ComicVine volume imported?" answer for one volume
 * after an import (#3854).
 *
 * The add-series dialog reads that status to decide between "this will create a
 * new series" and "already in your queue". The queue-movement refresh above
 * deliberately touches only the retained Queue/Session resources, so a cached
 * `imported: false` would otherwise survive a successful import and let a
 * re-selection inside the query's `staleTime` window promise a brand-new series
 * for a series the user just added. Marking the key stale forces the next
 * confirm step to ask the server again.
 */
export async function invalidateComicVineImportStatus(
  client: QueryClient,
  volumeId: number,
): Promise<void> {
  await Promise.all([
    invalidateComicVineDetails(client),
    client.invalidateQueries({
      queryKey: queryKeys.comicVine.importStatus(volumeId),
      exact: true,
    }),
  ])
}

/**
 * Refresh surfaces that show thread-level ComicVine mapping health after an
 * issue mapping confirm, replace, sibling mapping, or removal (#5264).
 *
 * Queue rows display "mapped N of M" counts from thread list data, and the
 * Roll manual picker reads mapping health from the scoped pool. Order does
 * not change, so queue pages are invalidated (not reset) to keep cursors
 * intact. Batched issue-card projections are refreshed so mapped badges and
 * confirmed covers stay current on every appearance.
 */
export async function invalidateAfterIssueMappingChange(client: QueryClient): Promise<void> {
  void refreshIssueAffinity(client)
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
    invalidateIssueCards(client),
  ])
}
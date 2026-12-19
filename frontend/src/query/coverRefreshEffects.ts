import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'
import {
  invalidateAfterIssueMappingChange,
  invalidateComicVineHydrationProjections,
} from './comicVineCacheEffects'

/**
 * Reconcile a deliberate exact-issue cover refresh started from the Queue
 * maintenance rows (#6204). The Refresh-Metadata call rewrites the confirmed
 * cover, so the Queue row summary/art, the shared issue-card projections and
 * the ComicVine identity reads all have to re-read the same exact issue.
 */
export async function invalidateAfterCoverRefresh(client: QueryClient): Promise<void> {
  await Promise.all([
    invalidateAfterIssueMappingChange(client),
    invalidateComicVineHydrationProjections(client),
    client.invalidateQueries({ queryKey: queryKeys.comicVine.all }),
  ])
}

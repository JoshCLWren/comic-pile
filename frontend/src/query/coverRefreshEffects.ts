import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'
import {
  invalidateAfterIssueMappingChange,
  invalidateComicVineHydrationProjections,
} from './cacheEffects'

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
    // #6267: ambient art uses the same resolved covers, so a corrected cover
    // must not linger in the cached exhibition scenes.
    client.invalidateQueries({ queryKey: queryKeys.creators.ambientShowcase() }),
  ])
}

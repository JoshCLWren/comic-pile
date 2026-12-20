import { refreshIssueAffinity } from './affinityCacheEffects'
import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'
import { clearComicVineIssueIntelligenceMany } from './comicVineCacheEffects'
import { invalidateIssueCards } from './issueCardsCacheEffects'

/**
 * Reconcile the surfaces a successful series-mapping commit changes (#6346).
 *
 * A commit writes confirmed issue identities and, when the provider supplies
 * them, their covers. It never moves an issue or changes reading state, so the
 * refresh is scoped to the issue-card projections, the Queue pages (whose
 * maintenance counts derive from the persisted confirmed mappings), the
 * ComicVine issue-intelligence reads and the ambient creator showcase, whose
 * sampled attribution and covers come from those identities. Roll bootstrap,
 * session/history, excluded views and duplicate advisories are deliberately
 * untouched: a mapping commit cannot change their answers, and invalidating
 * them would discard unrelated cached state.
 */
export async function invalidateAfterSeriesMappingCommit(
  client: QueryClient,
  issueIds: readonly number[],
): Promise<void> {
  void refreshIssueAffinity(client)
  await Promise.all([
    clearComicVineIssueIntelligenceMany(client, issueIds),
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    invalidateIssueCards(client),
    // Confirmed identities rewrite creator attribution and covers, which the
    // ambient showcase samples; keep its session-long cache coherent (#6267).
    client.invalidateQueries({ queryKey: queryKeys.creators.showcase(), exact: true }),
  ])
}

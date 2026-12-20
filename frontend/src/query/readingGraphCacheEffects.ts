import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'
import { invalidateReadingEligibility } from './readingProgressCacheEffects'

/**
 * Reading-graph cache effects (#7422). Moved out of the central cacheEffects.ts
 * so reading-graph repair changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/** Refresh every surface whose eligibility changed after an owner repair. */
export async function invalidateAfterReadingGraphRepair(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.readingGraph.all }),
    invalidateReadingEligibility(client, { includeAuthoringLists: true }),
  ])
}

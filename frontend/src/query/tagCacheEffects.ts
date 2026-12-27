import type { QueryClient } from '@tanstack/react-query'
import type { RollTagFiltersResponse } from '../services/api-roll'
import { seedRollWriteThrough } from './rollWriteThroughCacheEffects'
import { queryKeys } from './queryKeys'

/** Seed only a complete projection for the browser's current snoozes. */
export async function applySavedRollTagFilters(
  client: QueryClient,
  saved: RollTagFiltersResponse,
): Promise<void> {
  client.setQueryData(queryKeys.roll.tagFilters(), saved)
  if (await seedRollWriteThrough(client, saved)) return
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.dieState() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
  ])
}

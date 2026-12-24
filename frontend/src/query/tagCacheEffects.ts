import type { QueryClient } from '@tanstack/react-query'
import type { RollTagFiltersResponse } from '../services/api-roll'
import { queryKeys } from './queryKeys'

/**
 * Saved Roll tag filters (#6512): cache the PUT response, then refetch
 * die-state and the eligible pool once each. Bootstrap and the pending
 * selection are untouched, so a save can neither roll nor replace the comic.
 */
export async function applySavedRollTagFilters(
  client: QueryClient,
  saved: RollTagFiltersResponse,
): Promise<void> {
  client.setQueryData(queryKeys.roll.tagFilters(), saved)
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.dieState() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
  ])
}

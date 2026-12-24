import type { QueryClient } from '@tanstack/react-query'
import { readRollSnoozes, type RollTagFiltersResponse } from '../services/api-roll'
import type { EligibleIssueIdsResponse } from '../services/rollResourcesApi'
import { queryKeys } from './queryKeys'

/** Seed only a complete projection for the browser's current snoozes. */
export async function applySavedRollTagFilters(
  client: QueryClient,
  saved: RollTagFiltersResponse,
): Promise<void> {
  client.setQueryData(queryKeys.roll.tagFilters(), saved)
  const snoozes = [...new Set(readRollSnoozes())].sort((a, b) => a - b)
  const replySnoozes = saved.snoozed_thread_ids?.slice().sort((a, b) => a - b)
  const pool = saved.eligible_issue_ids
  const currentVersion = client.getQueryData<EligibleIssueIdsResponse>(queryKeys.roll.eligibleIssueIdsAll())?.pool_version ?? 0
  if (pool && saved.die_state && saved.pool_version != null &&
      saved.pool_version === pool.pool_version && saved.pool_version >= currentVersion &&
      saved.die_state.die === pool.die &&
      replySnoozes && snoozes.length === replySnoozes.length &&
      snoozes.every((id, index) => id === replySnoozes[index])) {
    await Promise.all([
      client.cancelQueries({ queryKey: queryKeys.roll.dieState() }),
      client.cancelQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
    ])
    const latestVersion = client.getQueryData<EligibleIssueIdsResponse>(queryKeys.roll.eligibleIssueIdsAll())?.pool_version ?? 0
    const latestSnoozes = [...new Set(readRollSnoozes())].sort((a, b) => a - b)
    if (saved.pool_version >= latestVersion && latestSnoozes.length === replySnoozes.length &&
        latestSnoozes.every((id, index) => id === replySnoozes[index])) {
      client.setQueryData(queryKeys.roll.dieState(), saved.die_state)
      client.setQueryData(queryKeys.roll.eligibleIssueIdsAll(), pool)
      return
    }
  }
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.dieState() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
  ])
}

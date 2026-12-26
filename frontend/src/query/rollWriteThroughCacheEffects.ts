import type { QueryClient } from '@tanstack/react-query'
import { readRollSnoozes } from '../services/api-roll'
import type { EligibleIssueIdsResponse } from '../services/rollResourcesApi'
import type { RollWriteThrough } from '../types'
import { queryKeys } from './queryKeys'

/*
 * Write-through cache effects (#7513). A Roll write that changes the pool
 * (save tag filters, snooze, unsnooze) returns the die state and eligible
 * pool it committed. The browser seeds those two reads from the reply and
 * starts no follow-up GET. The seed is used only when it is complete and
 * still current: the pool and die match, the reply was built from the
 * browser's own snooze list, and no newer pool is already in the cache.
 * Otherwise the caller falls back to the old invalidation.
 */

function sortedSnoozes(): number[] {
  return [...new Set(readRollSnoozes())].sort((a, b) => a - b)
}

function cachedPoolVersion(client: QueryClient): number {
  return client.getQueryData<EligibleIssueIdsResponse>(queryKeys.roll.eligibleIssueIdsAll())?.pool_version ?? 0
}

function sameIds(left: readonly number[], right: readonly number[]): boolean {
  return left.length === right.length && left.every((id, index) => id === right[index])
}

/**
 * Seed die state and the eligible pool from a write's reply.
 *
 * @returns true when both reads were seeded, false when the caller must
 * refresh them with the existing reads.
 */
export async function seedRollWriteThrough(
  client: QueryClient,
  reply: RollWriteThrough,
): Promise<boolean> {
  const pool = reply.eligible_issue_ids
  const dieState = reply.die_state
  const version = reply.pool_version
  const replySnoozes = reply.snoozed_thread_ids?.slice().sort((a, b) => a - b)
  if (!pool || !dieState || version == null || !replySnoozes) return false
  if (version !== pool.pool_version || dieState.die !== pool.die) return false
  if (version < cachedPoolVersion(client) || !sameIds(sortedSnoozes(), replySnoozes)) return false
  await Promise.all([
    client.cancelQueries({ queryKey: queryKeys.roll.dieState() }),
    client.cancelQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
  ])
  // A newer write or snooze change can land while the reads cancel.
  if (version < cachedPoolVersion(client) || !sameIds(sortedSnoozes(), replySnoozes)) return false
  client.setQueryData(queryKeys.roll.dieState(), dieState)
  client.setQueryData(queryKeys.roll.eligibleIssueIdsAll(), pool)
  return true
}

/**
 * Whether the cached pool was read or seeded after the latest committed
 * write, so the board needs no further read.
 */
export function isRollPoolCurrent(client: QueryClient): boolean {
  const writtenAt = client.getQueryData<number>(queryKeys.roll.committedWriteAt()) ?? 0
  const state = client.getQueryState(queryKeys.roll.eligibleIssueIdsAll())
  return state?.data !== undefined && state.dataUpdatedAt >= writtenAt
}

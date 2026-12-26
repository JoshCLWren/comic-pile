import type { QueryClient } from '@tanstack/react-query'
import type { DieStateResponse, EligibleIssueIdsResponse } from '../services/rollResourcesApi'
import type { RateResponsePayload, RollLastReadPayload } from '../types'
import { DICE_LADDER } from '../components/diceLadder'
import { queryKeys } from './queryKeys'

/*
 * Roll-domain cache effects (#6897). These moved out of the central
 * cacheEffects.ts so Roll changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/**
 * Seed the cached die-state from a mutation response that carries the full
 * projection (#7512). Cancel an in-flight read first so it cannot overwrite
 * the committed state with a pre-write answer.
 */
export async function hydrateRollDieState(
  client: QueryClient,
  dieState: DieStateResponse,
): Promise<void> {
  await client.cancelQueries({ queryKey: queryKeys.roll.dieState(), exact: true })
  client.setQueryData(queryKeys.roll.dieState(), dieState)
}

/**
 * Whether the cached eligible pool matches this write's version and was
 * fetched at or after the latest committed Roll write. A version match alone
 * is not enough after a retry: the board withholds a pool read older than the
 * committed-write stamp (#6029, #7512).
 */
export function isRollPoolCurrent(
  client: QueryClient,
  poolVersion: number | null | undefined,
): boolean {
  if (poolVersion == null) return false
  const pool = client.getQueryData<EligibleIssueIdsResponse>(
    queryKeys.roll.eligibleIssueIdsAll(),
  )
  if (!pool || pool.pool_version !== poolVersion) return false
  const committedWriteAt = client.getQueryData<number>(queryKeys.roll.committedWriteAt()) ?? 0
  const updatedAt = client.getQueryState(queryKeys.roll.eligibleIssueIdsAll())?.dataUpdatedAt ?? 0
  return updatedAt >= committedWriteAt
}

function lastReadTimestamp(record: RollLastReadPayload | null | undefined): number {
  const parsed = Date.parse(record?.read_at ?? '')
  return Number.isNaN(parsed) ? 0 : parsed
}

/**
 * Write the committed last-read record only when it is at least as new as the
 * cached one (#7512). A re-rating response for an old issue, or two saves whose
 * responses arrive out of order, must not replace a newer record in the browser.
 * Returns true when the cache holds a valid record and needs no invalidation.
 */
export async function hydrateRollLastRead(
  client: QueryClient,
  payload: RateResponsePayload,
): Promise<boolean> {
  const incoming = payload.roll_reconciliation?.last_read
  if (!incoming) return false
  const cached = client.getQueryData<RateResponsePayload | null>(queryKeys.roll.lastRead())
  const cachedRecord = cached?.roll_reconciliation?.last_read
  if (cachedRecord && lastReadTimestamp(cachedRecord) > lastReadTimestamp(incoming)) {
    return true
  }
  await client.cancelQueries({ queryKey: queryKeys.roll.lastRead(), exact: true })
  client.setQueryData(queryKeys.roll.lastRead(), payload)
  return true
}

/** The resources a rating/read response may carry to avoid follow-up GETs (#7512). */
export type RollScopedMutationHydration = {
  die_state?: DieStateResponse | null
  pool_version?: number | null
  issue?: { issue_id: number } | null
  last_read?: unknown | null
}

/**
 * Refresh only the scoped Roll resources a rating/read response did not carry.
 *
 * A complete response seeds die-state, the updated issue card and last-read
 * through the cache effects, so this only refreshes what is still missing and
 * falls back to the existing invalidation for partial responses. When the
 * response names the same pool version as the cached eligible pool, that pool
 * is still current and no eligible GET runs.
 */
export async function refreshRollScopedResourcesAfterMutation(
  client: QueryClient,
  result: RollScopedMutationHydration,
  options: { forcePoolRefresh?: boolean } = {},
): Promise<void> {
  const hasDieState = result.die_state != null
  const hasIssue = result.issue != null
  const hasLastRead = result.last_read != null
  const poolIsCurrent = !options.forcePoolRefresh && isRollPoolCurrent(client, result.pool_version)

  const tasks: Promise<unknown>[] = []
  if (!hasDieState) {
    tasks.push(client.invalidateQueries(
      { queryKey: queryKeys.roll.dieState(), exact: true },
      { throwOnError: true },
    ))
  }
  if (poolIsCurrent) {
    await client.cancelQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
  } else {
    tasks.push(client.invalidateQueries(
      { queryKey: queryKeys.roll.eligibleIssueIdsAll() },
      { throwOnError: true },
    ))
  }
  if (!hasLastRead) {
    tasks.push(client.invalidateQueries({ queryKey: queryKeys.roll.lastRead(), exact: true }))
  }
  if (!hasIssue) {
    tasks.push(client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }))
  }
  await Promise.all(tasks)
}

/**
 * Publish the committed logical die a successful Roll write returned.
 *
 * The die-state read is refetched after every die-changing write, but a slow
 * or failed refetch must never leave the header on the pre-write die or on a
 * fabricated d6 (#6029). The write's own response is authoritative for the die
 * it committed, so it seeds the cache first; the refetch then only confirms it.
 * It also stamps the write time, so the Roll pool never shows a projection
 * fetched before the write as if it were current.
 */
export function markRollCommittedWrite(client: QueryClient): void {
  // Every pool projection fetched before this moment is pre-write state. An
  // in-flight read started before the write could still land afterwards and
  // look current, so it is cancelled; only reads started from here count.
  void client.cancelQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
  client.setQueryData(queryKeys.roll.committedWriteAt(), Date.now())
}

/**
 * Mark a committed write whose pool is unchanged (a plain roll, with no passed
 * series). The board may hold its last ready faces while the reads refresh;
 * every other write leaves this marker older than the committed write and must
 * withhold stale faces until a fresh read lands (#6029/#6107).
 */
export function markRollSilentRefresh(client: QueryClient): void {
  const writtenAt = client.getQueryData<number>(queryKeys.roll.committedWriteAt()) ?? 0
  client.setQueryData(queryKeys.roll.silentRefreshAt(), writtenAt)
}

export function applyCommittedRollDie(client: QueryClient, die: number): void {
  markRollCommittedWrite(client)
  if (!DICE_LADDER.includes(die)) return
  client.setQueryData<DieStateResponse>(queryKeys.roll.dieState(), (current) =>
    current
      ? { ...current, die }
      : { die, ladder: [...DICE_LADDER], default_die: 6, last_roll: null },
  )
}

/**
 * Reconcile a committed Roll Again when both offer responses were lost.
 *
 * The scoped eligible read proves the pending series changed but does not carry the die. The
 * cached pre-write die is therefore advanced one rung locally only after that
 * proof; a later scoped read still confirms the authoritative value.
 */
export function applyRecoveredRollOffer(client: QueryClient): void {
  const current = client.getQueryData<DieStateResponse>(queryKeys.roll.dieState())
  markRollCommittedWrite(client)
  if (current == null || !DICE_LADDER.includes(current.die)) return
  const index = DICE_LADDER.indexOf(current.die)
  const die = DICE_LADDER[Math.min(index + 1, DICE_LADDER.length - 1)]
  client.setQueryData<DieStateResponse>(queryKeys.roll.dieState(), { ...current, die })
}

/**
 * Refresh the scoped Roll resources (die-state, eligible-issue-ids, cards).
 * Used by recovery/reconciliation paths that must not touch the scoped pool.
 *
 * A failed die-state or eligible-issue-ids refetch rejects (TanStack resolves
 * `invalidateQueries` on refetch failure by default), so recovery backs off
 * and callers never report a failed refresh as fresh. Cards stay best-effort,
 * mirroring `invalidateRollResourcesAfterSnooze`.
 */
export async function refetchRollScopedResources(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true }, { throwOnError: true }),
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }, { throwOnError: true }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
  ])
}

/**
 * Refresh the scoped Roll resources a committed snooze (Roll Again) changes.
 *
 * A committed snooze is the same native offer as Roll Again: it steps the
 * event-derived die, records the passed series in the browser cookie and moves
 * the pending pointer. The snooze hook publishes the scoped pool itself, so only the
 * scoped die, eligible ids and visible cards refresh here. A failed refetch
 * rejects, so the caller reports the stale state with a refresh-only retry
 * instead of presenting it as fresh (#6029).
 */
export async function invalidateRollResourcesAfterSnooze(
  client: QueryClient,
): Promise<void> {
  await refetchRollScopedResources(client)
}

/** Refresh scoped resources after an exact-snapshot undo of a rating (#7544). */
export async function invalidateAfterRatingUndo(client: QueryClient): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.all }),
    client.invalidateQueries({ queryKey: queryKeys.thread.all }),
    client.invalidateQueries({ queryKey: queryKeys.issueCards.all }),
    client.invalidateQueries({ queryKey: queryKeys.readerContext.all }),
  ])
}

/** Refresh scoped Roll + dependency reads after a blocked-roll prerequisite switch (#6496). */
export async function invalidateAfterRollPrerequisiteSwitch(client: QueryClient): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    client.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.lastRead() }),
    client.invalidateQueries({ queryKey: queryKeys.queue.pages() }),
  ])
}

/**
 * Refresh the resources that carry the die after a die command
 * (`POST /v2/roll/dice-command` or `POST /v2/roll/reset`).
 *
 * The die is server truth. Without this invalidation the cached die keeps the
 * pre-command value for the rest of the Roll session, so the header can keep
 * showing the die the reader just replaced.
 */
export async function invalidateAfterRollDieModeUpdate(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    // The Roll header now reads its selected die from the scoped resource, so a
    // die command must refresh that query too or the header keeps showing the
    // die the reader just replaced until the query's stale window elapses.
    client.invalidateQueries({
      queryKey: queryKeys.roll.dieState(),
      exact: true,
    }),
    // The scoped pool is bounded by the current die, so a die command can
    // change it without changing the snooze list.
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.issueCardsAll(),
    }),
  ])
}

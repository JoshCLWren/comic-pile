import type { QueryClient } from '@tanstack/react-query'
import type { DieStateResponse } from '../services/rollResourcesApi'
import { DICE_LADDER } from '../components/diceLadder'
import { queryKeys } from './queryKeys'

/*
 * Roll-domain cache effects (#6897). These moved out of the central
 * cacheEffects.ts so Roll changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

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

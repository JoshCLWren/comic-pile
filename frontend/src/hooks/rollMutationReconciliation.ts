import type { QueryClient } from '@tanstack/react-query'
import type { ProtectedRollMutationApi, RollScopedSnapshot } from '../services/apiTypes'
import { addRollSnooze } from '../services/api-roll'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import { queryClient as defaultQueryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { isWindowDefined, isNonNullObject } from '../utils/runtimeChecks'

const AUTH_RECOVERY_DELAYS_MS = [250, 500, 1000, 2000, 4000]

export type ProtectedRollMutationRecovery<T> =
  | { status: 'retried'; value: T }
  | { status: 'stale' }

export { isAmbiguousNetworkFailure } from './ambiguousNetworkFailure'

export function isAuthenticationMutationFailure(error: unknown): boolean {
  if (!error || !isNonNullObject(error)) return false

  // SAFETY: isNonNullObject(error) above guarantees a readable object; .response is an optional field.
  const response = (error as {
    response?: { status?: number; data?: { detail?: unknown } }
  }).response

  if (response?.status === 401) return true
  return response?.status === 403 && response.data?.detail === 'Not authenticated'
}

/**
 * Invalidate the scoped Roll resources (die-state, eligible ids, issue
 * cards) so active Roll observers refetch authoritative state (#6497).
 * This is the recovery path that replaces the retired aggregate read:
 * a 401/403/503 recovery never fetches anything but these scoped queries.
 */
export async function refreshRollScopedState(
  client: QueryClient = defaultQueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
  ])
}

/** Fetch one scoped snapshot through the protected mutation API. */
export async function fetchRollScopedSnapshot(
  issueIds: readonly number[] = [],
  mutationApi: ProtectedRollMutationApi = protectedRollMutationApi,
): Promise<RollScopedSnapshot> {
  return mutationApi.scopedSnapshot(issueIds)
}

/**
 * Whether the snapshot proves the expected mutation already committed:
 * - a rated issue whose card now reads as read/rated proves the rating;
 * - a last roll naming a different thread than the expected (snoozed)
 *   thread proves the snooze offer recorded its replacement.
 */
export function scopedSnapshotProvesCommit(
  snapshot: RollScopedSnapshot,
  expectedThreadId: number,
  ratedIssueId?: number | null,
): boolean {
  if (ratedIssueId != null) {
    const card = snapshot.cards.find((candidate) => candidate.issue_id === ratedIssueId)
    return Boolean(card && (card.status === 'read' || card.read_at != null || card.rating != null))
  }
  const lastRollThreadId = snapshot.dieState.last_roll?.thread_id
  return snapshot.dieState.last_roll != null && lastRollThreadId !== expectedThreadId
}

export interface AmbiguousRollMutationReconciliation {
  committed: boolean
  /** Authoritative scoped snapshot fetched while reconciling. */
  snapshot: RollScopedSnapshot
}

/**
 * Reconcile an ambiguous rating failure against the scoped resources: the
 * rated issue's own card is the proof, because a committed rating is exactly
 * what makes that card read as read/rated.
 */
export async function reconcileAmbiguousRollMutation(
  expectedThreadId: number,
  ratedIssueId?: number | null,
  mutationApi: ProtectedRollMutationApi = protectedRollMutationApi,
): Promise<AmbiguousRollMutationReconciliation> {
  const snapshot = await fetchRollScopedSnapshot(
    ratedIssueId != null ? [ratedIssueId] : [],
    mutationApi,
  )
  const committed = ratedIssueId != null
    ? snapshot.cards.some(
      (card) => card.issue_id === ratedIssueId
        && (card.status === 'read' || card.read_at != null || card.rating != null),
    )
    : scopedSnapshotProvesCommit(snapshot, expectedThreadId)
  return { committed, snapshot }
}

/**
 * Recover a committed Roll Again after both offer responses were lost.
 *
 * The scoped snapshot proves whether the pending series changed (the last
 * recorded roll names the replacement). Only then is the passed series
 * written into the browser-owned snooze cookie; `onCommitted` stamps the
 * write and seeds the next ladder rung before the scoped refresh.
 */
export async function reconcileAmbiguousRollOffer(
  expectedPendingThreadId: number,
  mutationApi: ProtectedRollMutationApi = protectedRollMutationApi,
  onCommitted?: () => void,
): Promise<AmbiguousRollMutationReconciliation> {
  const reconciliation = await reconcileAmbiguousRollMutation(
    expectedPendingThreadId,
    null,
    mutationApi,
  )
  if (!reconciliation.committed) return reconciliation

  addRollSnooze(expectedPendingThreadId)
  onCommitted?.()
  return {
    committed: true,
    snapshot: await fetchRollScopedSnapshot([], mutationApi),
  }
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => {
    window.setTimeout(resolve, ms)
  })
}

export async function recoverProtectedRollMutation<T>(
  expectedPendingThreadId: number,
  retryMutation: () => Promise<T>,
  wait: (ms: number) => Promise<void> = delay,
  mutationApi: ProtectedRollMutationApi = protectedRollMutationApi,
  ratedIssueId?: number | null,
): Promise<ProtectedRollMutationRecovery<T>> {
  for (let attempt = 0; attempt <= AUTH_RECOVERY_DELAYS_MS.length; attempt += 1) {
    if (attempt > 0) {
      await wait(AUTH_RECOVERY_DELAYS_MS[attempt - 1])
    }

    let snapshot: RollScopedSnapshot
    try {
      // Scoped probes skip the auth redirect, so a still-expired session is
      // retried on the backoff schedule instead of bouncing to /login.
      snapshot = await mutationApi.scopedSnapshot(
        ratedIssueId != null ? [ratedIssueId] : [],
      )
    } catch (error: unknown) {
      if (isAuthenticationMutationFailure(error) && attempt < AUTH_RECOVERY_DELAYS_MS.length) {
        continue
      }
      throw error
    }

    await refreshRollScopedState()

    if (scopedSnapshotProvesCommit(snapshot, expectedPendingThreadId, ratedIssueId)) {
      return { status: 'stale' }
    }

    return { status: 'retried', value: await retryMutation() }
  }

  return { status: 'stale' }
}

/** True when a browser window exists for timer-based recovery delays. */
export function hasRollRecoveryWindow(): boolean {
  return isWindowDefined()
}

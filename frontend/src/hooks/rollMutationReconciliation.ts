import type { ProtectedRollMutationApi, RollBootstrapApi } from '../services/apiTypes'
import { addRollSnooze } from '../services/api-roll'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import { rollBootstrapApi } from '../services/rollBootstrapApi'
import type { RollBootstrapResponse, RollBootstrapThread } from '../types/rollBootstrap'
import { isWindowDefined, isFunction, isNonNullObject } from '../utils/runtimeChecks'
import {
  writeRollPendingSelection,
  type RollPendingSelection,
  type RollPendingUserId,
} from '../state/rollPendingSelection'

export const ROLL_BOOTSTRAP_RECONCILED_EVENT = 'comic-pile:roll-bootstrap-reconciled'

const AUTH_RECOVERY_DELAYS_MS = [250, 500, 1000, 2000, 4000]

export type ProtectedRollMutationRecovery<T> =
  | { status: 'retried'; value: T }
  | { status: 'stale' }

export function normalizePendingThreadId(
  value: number | string | null | undefined,
): number | null {
  if (value === null || value === undefined) return null
  const normalized = Number(value)
  return Number.isFinite(normalized) ? normalized : null
}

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

export function publishRollBootstrap(state: RollBootstrapResponse): void {
  if (!isWindowDefined() || !isFunction(CustomEvent)) return

  window.dispatchEvent(new CustomEvent<RollBootstrapResponse>(
    ROLL_BOOTSTRAP_RECONCILED_EVENT,
    { detail: state },
  ))
}

export async function fetchAndPublishRollBootstrap(
  bootstrapApi: Pick<RollBootstrapApi, 'get'> = rollBootstrapApi,
): Promise<RollBootstrapResponse> {
  const state = await bootstrapApi.get()
  publishRollBootstrap(state)
  return state
}

export interface PendingThreadFromBootstrap {
  userId: number
  pendingThreadId: number | null
  activeThread: RollBootstrapThread | null | undefined
  rollPool: RollBootstrapThread[]
  lastRolledResult: number | null
}

/**
 * Extract pending thread info from a bootstrap response. This helper
 * allows recovery functions to accept the extracted data as parameters
 * instead of reading `pending_thread_id` directly from the bootstrap.
 */
export function extractPendingThreadFromBootstrap(
  bootstrap: RollBootstrapResponse,
): PendingThreadFromBootstrap {
  return {
    userId: bootstrap.user_id,
    pendingThreadId: normalizePendingThreadId(bootstrap.pending_thread_id),
    activeThread: bootstrap.active_thread,
    rollPool: bootstrap.roll_pool ?? [],
    lastRolledResult: bootstrap.last_rolled_result,
  }
}

export interface AmbiguousRollMutationReconciliation {
  committed: boolean
  /** Authoritative state fetched and published while reconciling. */
  bootstrap: RollBootstrapResponse
  /** The pending thread id derived from the bootstrap for recovery seeding. */
  pendingThreadId: number | null
}

export async function reconcileAmbiguousRollMutation(
  expectedPendingThreadId?: number,
  bootstrapApi: Pick<RollBootstrapApi, 'get'> = rollBootstrapApi,
): Promise<AmbiguousRollMutationReconciliation> {
  const state = await fetchAndPublishRollBootstrap(bootstrapApi)
  const pendingThreadId = normalizePendingThreadId(state.pending_thread_id)

  const committed = expectedPendingThreadId === undefined
    ? pendingThreadId === null
    : pendingThreadId !== expectedPendingThreadId

  return { committed, bootstrap: state, pendingThreadId }
}

/**
 * Recover a committed Roll Again after both offer responses were lost.
 *
 * The first bootstrap proves whether the pending series changed. Only then is
 * the passed series written into the browser-owned snooze cookie; a second
 * bootstrap publishes a pool that already excludes it. `onCommitted` stamps
 * the write and seeds the next ladder rung before that second read.
 */
export async function reconcileAmbiguousRollOffer(
  expectedPendingThreadId: number,
  bootstrapApi: Pick<RollBootstrapApi, 'get'> = rollBootstrapApi,
  onCommitted?: () => void,
): Promise<AmbiguousRollMutationReconciliation> {
  const reconciliation = await reconcileAmbiguousRollMutation(
    expectedPendingThreadId,
    bootstrapApi,
  )
  if (!reconciliation.committed) return reconciliation

  addRollSnooze(expectedPendingThreadId)
  onCommitted?.()
  const bootstrap = await fetchAndPublishRollBootstrap(bootstrapApi)
  // The offer response was lost, so nothing seeded the browser selection.
  // Recovery is the one remaining reader of the server pending pointer
  // (#6497 replaces this reconciliation path with scoped resources); seed
  // the browser-owned selection from the authoritative state it fetched so
  // RollPage itself never reads the Bootstrap pending fields.
  seedRollPendingSelectionFromBootstrap(
      bootstrap.user_id,
      normalizePendingThreadId(bootstrap.pending_thread_id),
      bootstrap.active_thread,
      bootstrap.roll_pool,
      bootstrap.last_rolled_result,
    )
  return {
    committed: true,
    bootstrap,
    pendingThreadId: reconciliation.pendingThreadId,
  }
}

/**
 * Seed the browser-owned pending selection from one authoritative Bootstrap
 * payload. Recovery-only (#6493): both offer responses were lost, so there
 * is no offer response to seed from. Returns the seeded selection, or null
 * when the payload names no pending thread.
 *
 * The pending thread details are extracted from the bootstrap by the caller
 * (which has permission to read `pending_thread_id`) and passed here.
 */
export function seedRollPendingSelectionFromBootstrap(
  userId: RollPendingUserId,
  pendingThreadId: number | null,
  activeThread: RollBootstrapThread | null | undefined,
  rollPool: RollBootstrapThread[],
  lastRolledResult: number | null,
): RollPendingSelection | null {
  if (pendingThreadId === null) return null
  const active = activeThread && activeThread.id === pendingThreadId ? activeThread : null
  const pooled = rollPool?.find((thread) => thread.id === pendingThreadId) ?? null
  const title = active?.title ?? pooled?.title
  if (!title) return null
  return writeRollPendingSelection(userId ?? 'anonymous', {
    threadId: pendingThreadId,
    issueId: active?.issue_id ?? pooled?.issue_id ?? null,
    title,
    result: lastRolledResult,
    issuesRemaining: active?.issues_remaining ?? 0,
    queuePosition: active?.queue_position ?? 0,
    totalIssues: active?.total_issues ?? null,
    readingProgress: active?.reading_progress ?? null,
    issueNumber: active?.issue_number ?? pooled?.issue_number ?? null,
    issueNumberAlias: active?.issue_number_alias ?? pooled?.issue_number_alias ?? null,
    providerIssueNumber: active?.provider_issue_number ?? pooled?.provider_issue_number ?? null,
    nextIssueId: active?.next_issue_id ?? pooled?.next_issue_id ?? null,
    nextIssueNumber: active?.next_issue_number ?? pooled?.next_issue_number ?? null,
    explanation: active?.explanation ?? pooled?.explanation ?? null,
  })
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
): Promise<ProtectedRollMutationRecovery<T>> {
  for (let attempt = 0; attempt <= AUTH_RECOVERY_DELAYS_MS.length; attempt += 1) {
    if (attempt > 0) {
      await wait(AUTH_RECOVERY_DELAYS_MS[attempt - 1])
    }

    let state: RollBootstrapResponse
    try {
      state = await mutationApi.bootstrap()
    } catch (error: unknown) {
      if (isAuthenticationMutationFailure(error) && attempt < AUTH_RECOVERY_DELAYS_MS.length) {
        continue
      }
      throw error
    }

    publishRollBootstrap(state)

    if (normalizePendingThreadId(state.pending_thread_id) !== expectedPendingThreadId) {
      return { status: 'stale' }
    }

    return { status: 'retried', value: await retryMutation() }
  }

  return { status: 'stale' }
}

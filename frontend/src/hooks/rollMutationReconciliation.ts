import type { ProtectedRollMutationApi, RollBootstrapApi } from '../services/apiTypes'
import { addRollSnooze } from '../services/api-roll'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import { rollBootstrapApi } from '../services/rollBootstrapApi'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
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

function normalizePendingThreadId(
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

export interface AmbiguousRollMutationReconciliation {
  committed: boolean
  /** Authoritative state fetched and published while reconciling. */
  bootstrap: RollBootstrapResponse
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

  return { committed, bootstrap: state }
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
  return {
    committed: true,
    bootstrap: await fetchAndPublishRollBootstrap(bootstrapApi),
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

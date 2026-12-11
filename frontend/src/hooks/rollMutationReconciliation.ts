import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'
import { addRollSnooze } from '../services/api-roll'
import { isNonNullObject, isWindowDefined } from '../utils/runtimeChecks'
import {
  writeRollPendingSelection,
  type RollPendingSelection,
  type RollPendingUserId,
} from '../state/rollPendingSelection'
import type { RollBootstrapResponse } from '../types/rollBootstrap'

export const ROLL_SCOPED_RESOURCES_RECONCILED_EVENT = 'comic-pile:roll-scoped-resources-reconciled'
/** Back-compat alias: bootstrap reconciliation event name retained. */
export const ROLL_BOOTSTRAP_RECONCILED_EVENT = ROLL_SCOPED_RESOURCES_RECONCILED_EVENT

const RECOVERY_DELAYS_MS = [250, 500, 1000, 2000, 4000]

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

export function isRecoverableMutationFailure(error: unknown): boolean {
  if (!error || !isNonNullObject(error)) return false
  const response = (error as { response?: { status?: number } }).response
  const status = response?.status
  return status === 401 || status === 403 || status === 503
}

/** Invalidate/refetch the Roll scoped resources (die-state, eligible-issue-ids, cards). */
export async function refetchRollScopedResources(queryClient: QueryClient): Promise<void> {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: queryKeys.roll.dieState(), exact: true }),
    queryClient.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
    queryClient.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
  ])
}

export function publishRollScopedResourcesReconciled(): void {
  if (!isWindowDefined() || typeof CustomEvent !== 'function') return
  window.dispatchEvent(new CustomEvent(ROLL_SCOPED_RESOURCES_RECONCILED_EVENT))
}

export interface AmbiguousRollMutationReconciliation {
  committed: boolean
}

/**
 * Reconcile an ambiguous Roll mutation by refetching scoped resources.
 * The browser-owned pending selection is the source of truth for pending state;
 * callers provide commit detection when they can.
 */
export async function reconcileAmbiguousRollMutation(
  queryClient: QueryClient,
  isCommitted: () => boolean = () => true,
): Promise<AmbiguousRollMutationReconciliation> {
  await refetchRollScopedResources(queryClient)
  publishRollScopedResourcesReconciled()
  return { committed: isCommitted() }
}

export async function reconcileAmbiguousRollOffer(
  expectedPendingThreadId: number,
  queryClient: QueryClient,
  options: {
    onCommitted?: () => void
    isCommitted?: () => boolean
  } = {},
): Promise<AmbiguousRollMutationReconciliation> {
  const isCommitted = options.isCommitted ?? (() => true)
  const reconciliation = await reconcileAmbiguousRollMutation(queryClient, isCommitted)
  if (!reconciliation.committed) return reconciliation

  addRollSnooze(expectedPendingThreadId)
  options.onCommitted?.()
  await refetchRollScopedResources(queryClient)
  publishRollScopedResourcesReconciled()
  return { committed: true }
}

/**
 * Seed the browser-owned pending selection from one authoritative Bootstrap
 * payload. Recovery-only (#6493): both offer responses were lost, so there
 * is no offer response to seed from.
 */
export function seedRollPendingSelectionFromBootstrap(
  bootstrap: RollBootstrapResponse | null | undefined,
  userId?: RollPendingUserId,
): RollPendingSelection | null {
  if (!bootstrap) return null
  const pendingThreadId = bootstrap.pending_thread_id ?? null
  if (pendingThreadId === null) return null
  const active = bootstrap.active_thread && bootstrap.active_thread.id === pendingThreadId
    ? bootstrap.active_thread
    : null
  const pooled = bootstrap.roll_pool?.find((thread) => thread.id === pendingThreadId) ?? null
  const title = active?.title ?? pooled?.title
  if (!title) return null
  return writeRollPendingSelection(userId ?? bootstrap.user_id, {
    threadId: pendingThreadId,
    issueId: active?.issue_id ?? pooled?.issue_id ?? null,
    title,
    result: bootstrap.last_rolled_result ?? active?.last_rolled_result ?? null,
    issuesRemaining: active?.issues_remaining ?? 0,
    queuePosition: active?.queue_position ?? 0,
    totalIssues: active?.total_issues ?? null,
    readingProgress: active?.reading_progress ?? null,
    issueNumber: active?.issue_number ?? pooled?.issue_number ?? null,
    issueNumberAlias: active?.issue_number_alias ?? null,
    providerIssueNumber: active?.provider_issue_number ?? null,
    nextIssueId: active?.next_issue_id ?? null,
    nextIssueNumber: active?.next_issue_number ?? null,
  })
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => {
    window.setTimeout(resolve, ms)
  })
}

export async function recoverProtectedRollMutation<T>(
  retryMutation: () => Promise<T>,
  options: {
    wait?: (ms: number) => Promise<void>
    queryClient: QueryClient
    isStale?: () => boolean
  },
): Promise<ProtectedRollMutationRecovery<T>> {
  const wait = options.wait ?? delay
  for (let attempt = 0; attempt <= RECOVERY_DELAYS_MS.length; attempt += 1) {
    if (attempt > 0) {
      await wait(RECOVERY_DELAYS_MS[attempt - 1])
    }

    try {
      await refetchRollScopedResources(options.queryClient)
    } catch (error: unknown) {
      if (isRecoverableMutationFailure(error) && attempt < RECOVERY_DELAYS_MS.length) {
        continue
      }
      throw error
    }

    publishRollScopedResourcesReconciled()

    if (options.isStale?.()) {
      return { status: 'stale' }
    }

    return { status: 'retried', value: await retryMutation() }
  }

  return { status: 'stale' }
}

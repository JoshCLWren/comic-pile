import type { QueryClient } from '@tanstack/react-query'
import { refetchRollScopedResources as refetchRollScopedResourcesEffect } from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'
import type { DieStateResponse, EligibleIssueIdsResponse, IssueCardsResponse } from '../services/rollResourcesApi'
import { addRollSnooze } from '../services/api-roll'
import { rollBootstrapPendingThreadId } from '../types/rollBootstrap'
import { isNonNullObject } from '../utils/runtimeChecks'
import {
  writeRollPendingSelection,
  type RollPendingSelection,
  type RollPendingUserId,
} from '../state/rollPendingSelection'
import type { RollBootstrapResponse } from '../types/rollBootstrap'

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
  // SAFETY: isNonNullObject(error) above guarantees a readable object; .response is an optional field.
  const response = (error as { response?: { status?: number } }).response
  const status = response?.status
  return status === 401 || status === 403 || status === 503
}

/** Invalidate/refetch the Roll scoped resources (die-state, eligible-issue-ids, cards). */
export async function refetchRollScopedResources(queryClient: QueryClient): Promise<void> {
  await refetchRollScopedResourcesEffect(queryClient)
}

export interface AmbiguousRollMutationReconciliation {
  committed: boolean
}

type DieStateLastRoll = DieStateResponse['last_roll']

function cachedLastRoll(queryClient: QueryClient): DieStateLastRoll | undefined {
  return queryClient.getQueryData<DieStateResponse>(queryKeys.roll.dieState())?.last_roll
}

/**
 * Whether the newest roll event changed between two die-state reads. A
 * committed offer always inserts a `roll` event, which is what die-state's
 * `last_roll` reports, so a new event proves the lost offer landed.
 */
export function rollEventAdvanced(
  before: DieStateLastRoll | undefined,
  after: DieStateLastRoll | undefined,
): boolean {
  if (after?.rolled_at == null) return false
  if (before?.rolled_at == null) return true
  return after.rolled_at !== before.rolled_at || after.thread_id !== before.thread_id
}

/**
 * Reconcile an ambiguous Roll mutation by refetching scoped resources.
 *
 * The scoped resources carry no server pending pointer, so a commit is
 * reported only when the caller can prove it. Without a proof the result is
 * unresolved (`committed: false`): the caller keeps the browser-owned pending
 * selection and surfaces the error instead of silently dropping the write.
 */
export async function reconcileAmbiguousRollMutation(
  queryClient: QueryClient,
  isCommitted: () => boolean = () => false,
): Promise<AmbiguousRollMutationReconciliation> {
  await refetchRollScopedResources(queryClient)
  return { committed: isCommitted() }
}

function cachedEligibleIssueIdSets(queryClient: QueryClient, updatedSince = 0): Set<number>[] {
  return queryClient
    .getQueryCache()
    .findAll({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
    .flatMap((query) => {
      // SAFETY: every query under the eligible-issue-ids prefix caches an EligibleIssueIdsResponse.
      const data = query.state.data as EligibleIssueIdsResponse | undefined
      return data && query.state.dataUpdatedAt >= updatedSince ? [new Set(data.issue_ids)] : []
    })
}

/**
 * Recover a rating whose response was lost. A committed rating marks the exact
 * issue read, and a read issue is never eligible, so the rating is proven
 * committed when the issue was in a cached eligible pool before the write and
 * is absent from every pool refetched during reconciliation. Anything else
 * stays unresolved.
 */
export async function reconcileAmbiguousRollRating(
  issueId: number,
  queryClient: QueryClient,
): Promise<AmbiguousRollMutationReconciliation> {
  const wasEligible = cachedEligibleIssueIdSets(queryClient).some((ids) => ids.has(issueId))
  const startedAt = Date.now()
  return reconcileAmbiguousRollMutation(queryClient, () => {
    if (!wasEligible) return false
    const refetched = cachedEligibleIssueIdSets(queryClient, startedAt)
    return refetched.length > 0 && refetched.every((ids) => !ids.has(issueId))
  })
}

/**
 * Recover a Roll Again whose offer responses were both lost. The offer is
 * proven committed only when the refetched die-state reports a newer roll
 * event than the one cached before the write.
 */
export async function reconcileAmbiguousRollOffer(
  expectedPendingThreadId: number,
  queryClient: QueryClient,
  options: {
    onCommitted?: () => void
    isCommitted?: () => boolean
  } = {},
): Promise<AmbiguousRollMutationReconciliation> {
  const before = cachedLastRoll(queryClient)
  const isCommitted = options.isCommitted
    ?? (() => rollEventAdvanced(before, cachedLastRoll(queryClient)))
  const reconciliation = await reconcileAmbiguousRollMutation(queryClient, isCommitted)
  if (!reconciliation.committed) return reconciliation

  addRollSnooze(expectedPendingThreadId)
  options.onCommitted?.()
  await refetchRollScopedResources(queryClient)
  return { committed: true }
}

/**
 * Seed the browser-owned pending selection from the newest roll event after a
 * proven Roll Again whose offer responses were both lost. die-state names the
 * winner's thread, issue and result; the cached issue card supplies the title.
 * Returns null, writing nothing, when either is unavailable.
 */
export function seedRollPendingSelectionFromLastRoll(
  queryClient: QueryClient,
  userId: RollPendingUserId,
): RollPendingSelection | null {
  const roll = cachedLastRoll(queryClient)
  if (roll?.thread_id == null || roll.issue_id == null) return null
  const issueId = roll.issue_id
  const card = queryClient
    .getQueriesData<IssueCardsResponse>({ queryKey: queryKeys.roll.issueCardsAll() })
    .flatMap(([, data]) => data?.items ?? [])
    .find((item) => item.issue_id === issueId && item.thread_id === roll.thread_id)
  if (!card) return null
  return writeRollPendingSelection(userId, {
    threadId: roll.thread_id,
    issueId,
    title: card.thread_title,
    result: roll.result ?? null,
    issueNumber: card.issue_number,
    issueNumberAlias: card.issue_number_alias ?? null,
    providerIssueNumber: card.provider_issue_number ?? null,
  })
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
  const pendingThreadId = rollBootstrapPendingThreadId(bootstrap)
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

  
    if (options.isStale?.()) {
      return { status: 'stale' }
    }

    return { status: 'retried', value: await retryMutation() }
  }

  return { status: 'stale' }
}

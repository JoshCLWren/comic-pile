import { useCallback, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import type { CacheEffectsApi, ProtectedRollMutationApi, RollMutationDeps } from '../services/apiTypes'
import {
  applyCommittedRollDie,
  applyRecoveredRollOffer,
  invalidateRollResourcesAfterSnooze,
} from '../query/cacheEffects'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import {
  isAmbiguousNetworkFailure,
  isAuthenticationMutationFailure,
  reconcileAmbiguousRollOffer,
  recoverProtectedRollMutation,
} from './rollMutationReconciliation'
import { clearRollPendingSelection, useOptionalAuthUserId } from '../state/rollPendingSelection'

type SnoozeResult = Awaited<ReturnType<typeof protectedRollMutationApi.snooze>> | undefined

/**
 * Result of one committed Snooze submission.
 *
 * The mutation owns the single authoritative scoped refresh, so callers must
 * read the refresh outcome from this value instead of the hook's render state:
 * a `hasRefreshError` field captured in the caller's closure is the value from
 * the render *before* the mutation settled and cannot report a failure that the
 * mutation just recorded.
 */
export interface SnoozeMutationOutcome {
  /** Backend response for a committed snooze; undefined when the call reconciled without one. */
  response: SnoozeResult
  /** True when the post-mutation scoped refresh published fresh state. */
  refreshed: boolean
  /** Failure from the exhausted refresh attempts, when `refreshed` is false. */
  refreshError: unknown
}

interface RefreshOutcome {
  refreshed: boolean
  error: unknown
}

const SNOOZE_REFRESH_ATTEMPTS = 2

export function useSnooze(deps: RollMutationDeps = {}) {
  const { protectedApi, cacheEffects } = deps
  const protectedRollApi = protectedApi ?? protectedRollMutationApi
  const invalidateRollResources = cacheEffects?.invalidateRollResourcesAfterSnooze ?? invalidateRollResourcesAfterSnooze
  const queryClient = useQueryClient()
  const userId = useOptionalAuthUserId()
  const [isPending, setIsPending] = useState(false)
  const [isError, setIsError] = useState(false)
  const [refreshError, setRefreshError] = useState<unknown>(null)
  const inFlightRequest = useRef<Promise<SnoozeMutationOutcome> | null>(null)
  const refreshRequest = useRef<Promise<RefreshOutcome> | null>(null)

  const refreshAuthoritativeState = useCallback(async (): Promise<RefreshOutcome> => {
    if (refreshRequest.current) return refreshRequest.current

    const request = (async (): Promise<RefreshOutcome> => {
      for (let attempt = 1; attempt <= SNOOZE_REFRESH_ATTEMPTS; attempt += 1) {
        try {
          // The header die and the board pool are scoped reads; a failure
          // here is a failed refresh, never a silently stale "success".
          // This single pass already covers die-state, eligible ids and
          // cards, so no second scoped invalidation is issued.
          await invalidateRollResources(queryClient)
          setRefreshError(null)
          return { refreshed: true, error: null }
        } catch (error: unknown) {
          if (attempt === SNOOZE_REFRESH_ATTEMPTS) {
            setRefreshError(error)
            return { refreshed: false, error }
          }
        }
      }
      return { refreshed: false, error: null }
    })()

    refreshRequest.current = request
    try {
      return await request
    } finally {
      refreshRequest.current = null
    }
  }, [invalidateRollResources, queryClient])

  const retryRefresh = useCallback(async (): Promise<boolean> => {
    setIsPending(true)
    try {
      const outcome = await refreshAuthoritativeState()
      return outcome.refreshed
    } finally {
      setIsPending(false)
    }
  }, [refreshAuthoritativeState])

  const mutate = async (expectedPendingThreadId?: number): Promise<SnoozeMutationOutcome> => {
    if (inFlightRequest.current) return inFlightRequest.current
    if (refreshRequest.current) {
      const outcome = await refreshRequest.current
      return { response: undefined, refreshed: outcome.refreshed, refreshError: outcome.error }
    }

    setIsPending(true)
    setIsError(false)
    setRefreshError(null)

    const request: Promise<SnoozeMutationOutcome> = (async () => {
      try {
        const result = await protectedRollApi.snooze(expectedPendingThreadId)
        applyCommittedRollDie(queryClient, result.current_die)
        // The offer client seeded the replacement selection from its
        // response, so the snoozed thread's selection is already superseded.
        const refresh = await refreshAuthoritativeState()
        return { response: result, refreshed: refresh.refreshed, refreshError: refresh.error }
      } catch (error: unknown) {
        if (
          expectedPendingThreadId !== undefined
          && isAuthenticationMutationFailure(error)
        ) {
          try {
            const recovery = await recoverProtectedRollMutation(
              expectedPendingThreadId,
              () => protectedRollApi.snooze(expectedPendingThreadId),
              undefined,
              protectedRollApi,
            )
            if (recovery.status === 'retried') {
              applyCommittedRollDie(queryClient, recovery.value.current_die)
              const refresh = await refreshAuthoritativeState()
              return {
                response: recovery.value,
                refreshed: refresh.refreshed,
                refreshError: refresh.error,
              }
            }
          } catch (_recoveryError: unknown) {
            // Recovery failure is exposed via isError / refreshError; no console fallback.
          }
        }

        if (isAmbiguousNetworkFailure(error)) {
          // The offer may have committed and only its response was lost. The
          // offer client keeps the unanswered idempotency key, so one replay
          // returns the stored offer - including the passed series, which the
          // client writes into the browser snooze cookie - and never records a
          // second snooze or a second die step. If the replay is also lost,
          // the scoped snapshot's last roll proves a commit and lets
          // reconciliation restore the browser snooze cookie.
          try {
            const replayed = await protectedRollApi.snooze(expectedPendingThreadId)
            applyCommittedRollDie(queryClient, replayed.current_die)
            const refresh = await refreshAuthoritativeState()
            return { response: replayed, refreshed: refresh.refreshed, refreshError: refresh.error }
          } catch (replayError: unknown) {
            if (
              expectedPendingThreadId !== undefined
              && isAmbiguousNetworkFailure(replayError)
            ) {
              try {
                const recovered = await reconcileAmbiguousRollOffer(
                  expectedPendingThreadId,
                  protectedRollApi,
                  () => applyRecoveredRollOffer(queryClient),
                )
                if (recovered.committed) {
                  // The server receipt is still unanswered, but the scoped
                  // snapshot proves the snooze and replacement committed.
                  // The snoozed thread is no longer the pending selection.
                  clearRollPendingSelection(userId, { threadId: expectedPendingThreadId })
                  setIsError(false)
                  setRefreshError(null)
                  return { response: undefined, refreshed: true, refreshError: null }
                }
              } catch (recoveryError: unknown) {
                // Keep the original mutation failure as the user-visible
                // error; the unanswered offer key remains available to retry.
                setRefreshError(recoveryError)
              }
            }
            // The unanswered key stays stored for the next attempt; the
            // original failure is surfaced below.
          }
        }

        setIsError(true)
        throw error
      }
    })()

    inFlightRequest.current = request

    try {
      return await request
    } finally {
      inFlightRequest.current = null
      setIsPending(false)
    }
  }

  return {
    mutate,
    retryRefresh,
    isPending,
    isError,
    refreshError,
    hasRefreshError: refreshError !== null,
  }
}

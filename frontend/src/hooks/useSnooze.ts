import { useCallback, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import type { ProtectedRollMutationApi, RollMutationDeps } from '../services/apiTypes'
import {
  applyCommittedRollDie,
  applyRecoveredRollOffer,
  invalidateRollResourcesAfterSnooze,
} from '../query/rollCacheEffects'
import { seedRollWriteThrough } from '../query/rollWriteThroughCacheEffects'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import type { SnoozeSessionResponse } from '../types'
import {
  isAmbiguousNetworkFailure,
  isAuthenticationMutationFailure,
  reconcileAmbiguousRollOffer,
  recoverProtectedRollMutation,
} from './rollMutationReconciliation'

type SnoozeResult = Awaited<ReturnType<typeof protectedRollMutationApi.snooze>> | undefined

export interface SnoozeMutationOutcome {
  response: SnoozeResult
  refreshed: boolean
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
          // A committed snooze refetches the scoped die-state, eligible ids
          // and cards; it never reads the bootstrap projection.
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

  /** Apply a committed snooze; seed its reply or fall back to a refresh (#7513). */
  const settleCommittedSnooze = useCallback(
    async (result: SnoozeSessionResponse): Promise<RefreshOutcome> => {
      applyCommittedRollDie(queryClient, result.current_die)
      if (result.write_through && await seedRollWriteThrough(queryClient, result.write_through)) {
        setRefreshError(null)
        return { refreshed: true, error: null }
      }
      return refreshAuthoritativeState()
    },
    [queryClient, refreshAuthoritativeState],
  )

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
        const refresh = await settleCommittedSnooze(result)
        return { response: result, refreshed: refresh.refreshed, refreshError: refresh.error }
      } catch (error: unknown) {
        if (expectedPendingThreadId !== undefined && isAuthenticationMutationFailure(error)) {
          try {
            const recovery = await recoverProtectedRollMutation(
              () => protectedRollApi.snooze(expectedPendingThreadId),
              { queryClient },
            )
            if (recovery.status === 'retried') {
              const refresh = await settleCommittedSnooze(recovery.value)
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
          try {
            const replayed = await protectedRollApi.snooze(expectedPendingThreadId)
            const refresh = await settleCommittedSnooze(replayed)
            return { response: replayed, refreshed: refresh.refreshed, refreshError: refresh.error }
          } catch (replayError: unknown) {
            if (expectedPendingThreadId !== undefined && isAmbiguousNetworkFailure(replayError)) {
              try {
                const recovered = await reconcileAmbiguousRollOffer(
                  expectedPendingThreadId,
                  queryClient,
                  { onCommitted: () => applyRecoveredRollOffer(queryClient) },
                )
                if (recovered.committed) {
                  setIsError(false)
                  setRefreshError(null)
                  return { response: undefined, refreshed: true, refreshError: null }
                }
              } catch (recoveryError: unknown) {
                setRefreshError(recoveryError)
              }
            }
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

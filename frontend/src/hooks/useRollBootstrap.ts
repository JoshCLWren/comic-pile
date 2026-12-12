import { useCallback, useEffect, useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import type { RollBootstrapResponse } from '../types/rollBootstrap'
import type { RollBootstrapApi } from '../services/apiTypes'
import { rollBootstrapApi } from '../services/rollBootstrapApi'
import { getApiErrorStatus } from '../utils/apiError'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'

/** Best-effort browser IANA timezone used to timestamp the reading session. */
export function resolveBrowserTimezone(): string | undefined {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || undefined
  } catch {
    return undefined
  }
}

export function useRollBootstrap(api?: RollBootstrapApi) {
  const bootstrapApi = api ?? rollBootstrapApi
  // Bumped on every fetch so a stale in-flight request can be identified and
  // ignored once a newer fetch has superseded it (mirrors the pre-React-Query
  // generation guard).
  const requestGenerationRef = useRef(0)

  const { data, isPending, isError, error, failureCount, isSuccess, refetch } = useQuery({
    queryKey: queryKeys.roll.bootstrap(),
    queryFn: async (): Promise<RollBootstrapResponse | null> => {
      const generation = ++requestGenerationRef.current
      try {
        const result = await bootstrapApi.get(resolveBrowserTimezone())
        // A newer fetch superseded this request before it settled. Keep the authoritative cache instead of applying stale data.
        if (generation !== requestGenerationRef.current) {
          return queryClient.getQueryData<RollBootstrapResponse | null>(
            queryKeys.roll.bootstrap(),
          ) ?? null
        }
        return result
      } catch (err) {
        // A sessionless reader is a valid empty projection, not a page error:
        // GET /v2/roll/bootstrap is read-only and never creates the session
        // (#4490). Roll renders from the scoped resources and the first Roll
        // write initializes the session server-side (#6497).
        if (getApiErrorStatus(err) === 404) return null
        const normalized =
          err instanceof Error ? err : new Error('Failed to fetch roll bootstrap')
        if (generation !== requestGenerationRef.current) {
          // Stale failure: leave the authoritative cache untouched.
          return (
            queryClient.getQueryData<RollBootstrapResponse | null>(
              queryKeys.roll.bootstrap(),
            ) ?? null
          )
        }
        throw normalized
      }
    },
  })

  // React Query resets `failureCount` to 0 on every fetch, including the retry
  // a user starts from the Retry affordance. Keying the bounded loading state
  // on `failureCount` alone therefore drops RollPage back to the bare loading
  // splash the instant someone presses Retry, which is the frozen-splash symptom
  // issue #3429 exists to remove. Latch the first failure instead so the
  // affordance survives user-initiated retries until the load actually succeeds.
  const [hasFailedLoad, setHasFailedLoad] = useState(false)
  useEffect(() => {
    if (failureCount > 0) {
      setHasFailedLoad(true)
    } else if (isSuccess) {
      setHasFailedLoad(false)
    }
  }, [failureCount, isSuccess])

  const refetchBootstrap = useCallback(async (): Promise<RollBootstrapResponse> => {
    const result = await refetch()
    if (result.isError) throw result.error ?? new Error('Failed to fetch roll bootstrap')
    // The refetch result carries the settled data even though the query observer
    // re-renders asynchronously, so return it directly instead of re-reading the
    // cache (which can still hold the pre-refetch value at this microtask boundary).
    const fresh = result.data
    if (fresh == null) throw new Error('Failed to fetch roll bootstrap')
    return fresh
  }, [refetch])

  return {
    data: data ?? null,
    isPending,
    isError,
    // SAFETY: the bootstrap queryFn normalizes failures to Error, so the query error value is Error | null.
    error: (error as Error | null) ?? null,
    // Number of failed attempts so far. The shared retry policy keeps a
    // timed-out bootstrap in pending through several retries (issue #3429).
    failureCount,
    // True while the initial load is still trying after at least one failure,
    // including the retries a user starts from the Retry affordance. Keyed on
    // isPending (already observed) rather than isFetching so the retry
    // affordance never adds a new render subscription of its own.
    isRetrying: isPending && hasFailedLoad,
    refetch: refetchBootstrap,
  }
}

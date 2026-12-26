import { useRef, useState } from 'react'
import type { CacheEffectsApi, ProtectedRollMutationApi } from '../services/apiTypes'
import { applyRatedThreadCache } from '../query/cacheEffects'
import { applyCommittedRollDie } from '../query/rollCacheEffects'
import { queryClient } from '../query/queryClient'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import type { RatePayload, RateResponsePayload } from '../types'
import {
  isAuthenticationMutationFailure,
  recoverProtectedRollMutation,
} from './rollMutationReconciliation'
import { isRollPoolCurrent, refreshRollScopedResourcesAfterMutation } from '../query/rollCacheEffects'
import { addRollSnooze } from '../services/api-roll'
import { useLikedPreference } from './useLikedThreshold'
import { preferencesApi } from '../services/api-preferences'
import { defaultLikedThreshold } from '../utils/likedThreshold'

/**
 * Whether a committed Roll-offer rating should temporarily snooze its thread
 * so the next roll does not offer it again (#4699).
 */
function shouldSnoozeAfterRating(
  data: RatePayload,
  issuesRemaining: number | undefined,
  likedThreshold: number,
): boolean {
  if (data.source !== 'roll_offer') return false
  if (!(data.rating < likedThreshold)) return false
  if (issuesRemaining !== undefined && issuesRemaining <= 0) return false
  return true
}

export interface RateMutationOutcome {
  rate: RateResponsePayload | undefined
  refreshed: boolean
}

export interface RateDeps {
  protectedApi?: ProtectedRollMutationApi
  cacheEffects?: CacheEffectsApi
  queryClientInstance?: typeof queryClient
  /**
   * Whether the rating surface is open. Its liked-line read starts only then,
   * so Roll's mount budget stays unchanged (#4276).
   */
  likedThresholdEnabled?: boolean
}

export function useRate(deps: RateDeps = {}) {
  const {
    protectedApi,
    cacheEffects,
    queryClientInstance,
    likedThresholdEnabled = false,
  } = deps
  const likedPreference = useLikedPreference({ enabled: likedThresholdEnabled })
  const protectedRollApi = protectedApi ?? protectedRollMutationApi
  const applyCache = cacheEffects?.applyRatedThreadCache ?? applyRatedThreadCache
  const applyCommittedDie = cacheEffects?.applyCommittedRollDie ?? applyCommittedRollDie
  const client = queryClientInstance ?? queryClient
  const [isPending, setIsPending] = useState(false)
  const [isError, setIsError] = useState(false)
  const inFlightRequest = useRef<Promise<RateMutationOutcome> | null>(null)

  // The rating panel starts the liked-line read when it opens. A save in its
  // first frames awaits that answer instead of deciding on the fallback, which
  // could disagree with the server's stored line.
  const resolveLikedThreshold = async (): Promise<number> => {
    // Read the cache directly: another rating surface may have landed the
    // answer since this render, and a landed answer must never be refetched.
    const cached = likedPreference.client.getQueryData<{ liked_threshold?: number }>(
      likedPreference.key,
    )
    if (cached) return cached.liked_threshold ?? defaultLikedThreshold
    if (!likedPreference.canRead) return defaultLikedThreshold
    try {
      // Join the panel’s pending request instead of canceling or refetching it.
      const result = await likedPreference.client.ensureQueryData({
        queryKey: likedPreference.key,
        queryFn: preferencesApi.get,
      })
      return result.liked_threshold ?? defaultLikedThreshold
    } catch {
      return defaultLikedThreshold
    }
  }

  const mutate = async (data: RatePayload): Promise<RateMutationOutcome> => {
    if (inFlightRequest.current) return inFlightRequest.current

    setIsPending(true)
    setIsError(false)
    // Resolve in parallel with the write: the snooze decision below is the
    // only consumer, and the write never waits on this read.
    const likedThresholdPromise = resolveLikedThreshold()

    // A committed rating applies its cache effects, then refreshes the scoped
    // Roll resources. A failed refresh reports `refreshed: false` on every path.
    const finishCommittedRate = async (
      result: Awaited<ReturnType<typeof protectedRollApi.rate>>,
    ): Promise<RateMutationOutcome> => {
      // Write the browser snooze before cache effects run so any pool
      // invalidation reads the new snooze list (#7512).
      const snoozeAdded = shouldSnoozeAfterRating(
        data,
        result?.issues_remaining,
        await likedThresholdPromise,
      )
      if (snoozeAdded) addRollSnooze(data.thread_id)

      if (result?.die_after != null) {
        applyCommittedDie(client, result.die_after)
      }
      // If the cache effect treats the pool as current, it skips its own
      // invalidation, so a newly added snooze needs an explicit refresh.
      const poolSkippedByCacheEffects = isRollPoolCurrent(client, result?.pool_version)
      await applyCache(client, result)

      try {
        // #7512: the response already seeded die-state, the updated card and
        // last-read; refresh only the resources it did not carry.
        await refreshRollScopedResourcesAfterMutation(client, result, {
          forcePoolRefresh: snoozeAdded && poolSkippedByCacheEffects,
        })
        return { rate: result, refreshed: true }
      } catch (reconciliationError: unknown) {
        console.error(
          'Rating saved but authoritative Roll scoped resources failed to refresh:',
          reconciliationError,
        )
        return { rate: result, refreshed: false }
      }
    }

    const request: Promise<RateMutationOutcome> = (async () => {
      try {
        return await finishCommittedRate(await protectedRollApi.rate(data))
      } catch (error: unknown) {
        if (isAuthenticationMutationFailure(error)) {
          try {
            const recovery = await recoverProtectedRollMutation(
              () => protectedRollApi.rate(data),
              { queryClient: client },
            )
            if (recovery.status === 'retried') {
              return await finishCommittedRate(recovery.value)
            }
          } catch (recoveryError: unknown) {
            console.error(
              'Failed to recover rating after authentication expiry:',
              recoveryError,
            )
          }
        }

        // A filter, a hold or another reader action can remove the issue from
        // eligibility without persisting this rating. Only a matching write
        // receipt confirms it; the explicit retry reuses the unanswered key.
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

  return { mutate, isPending, isError }
}

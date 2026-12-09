import { useRef, useState } from 'react'
import type { CacheEffectsApi, ProtectedRollMutationApi, RollMutationDeps } from '../services/apiTypes'
import { applyCommittedRollDie, applyRatedThreadCache } from '../query/cacheEffects'
import { queryClient } from '../query/queryClient'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import type { RatePayload, RateResponsePayload } from '../types'
import {
  isAmbiguousNetworkFailure,
  isAuthenticationMutationFailure,
  reconcileAmbiguousRollMutation,
  recoverProtectedRollMutation,
  refreshRollScopedState,
} from './rollMutationReconciliation'
import { addRollSnooze } from '../services/api-roll'
import { RATING_THRESHOLD } from '../pages/RollPage/utils'
import {
  clearRollPendingSelection,
  useOptionalAuthUserId,
} from '../state/rollPendingSelection'

/**
 * Whether a committed Roll-offer rating should temporarily snooze its thread
 * so the next roll does not offer it again (#4699).
 *
 * A below-threshold rating steps the die up and seats the series beyond the
 * die-sized pool, but that seating cannot keep a comic out of the pool when
 * the eligible set is smaller than the die itself (the pool then covers the
 * whole library). The browser-owned temporary snooze is the mechanism that
 * removes the comic from the next pool in that case, and it is also applied
 * when the seating already placed it beyond the pool. A finished series
 * leaves the pool through completion, and manual (`direct`) ratings never
 * carry Roll's queue semantics, so neither snoozes.
 */
function shouldSnoozeAfterRating(
  data: RatePayload,
  issuesRemaining: number | undefined,
): boolean {
  if (data.source !== 'roll_offer') return false
  if (!(data.rating < RATING_THRESHOLD)) return false
  // A finished series leaves the pool through completion, so it needs no
  // snooze. When the remaining count is unavailable (a reconciled ambiguous
  // rating), snooze: the thread was just offered and is presumed still in
  // play, and the entry expires at midnight.
  if (issuesRemaining !== undefined && issuesRemaining <= 0) return false
  return true
}

/**
 * Result of one successful Rate mutation.
 *
 * `refreshed` is true when the scoped Roll resources were invalidated and
 * refetched after the rating committed, or false when that follow-up refresh
 * failed. Callers must not issue a second refresh of their own.
 */
export interface RateMutationOutcome {
  rate: RateResponsePayload | undefined
  refreshed: boolean
}

export interface RateDeps extends RollMutationDeps {
  queryClientInstance?: typeof queryClient
}

export function useRate(deps: RateDeps = {}) {
  const { protectedApi, cacheEffects, queryClientInstance } = deps
  const protectedRollApi = protectedApi ?? protectedRollMutationApi
  const applyCache = cacheEffects?.applyRatedThreadCache ?? applyRatedThreadCache
  const applyCommittedDie = cacheEffects?.applyCommittedRollDie ?? applyCommittedRollDie
  const client = queryClientInstance ?? queryClient
  const userId = useOptionalAuthUserId()
  const [isPending, setIsPending] = useState(false)
  const [isError, setIsError] = useState(false)
  const inFlightRequest = useRef<Promise<RateMutationOutcome> | null>(null)

  // A successful read/rating of the exact pending issue clears the
  // browser-owned selection (#6493); a failed rating never reaches here, and
  // an unrelated issue never matches, so both keep the selection.
  const clearMatchingPending = (data: RatePayload) => {
    clearRollPendingSelection(userId, { threadId: data.thread_id, issueId: data.issue_id ?? null })
  }

  const refreshScoped = async (): Promise<boolean> => {
    try {
      await refreshRollScopedState(client)
      return true
    } catch (reconciliationError: unknown) {
      console.error(
        'Rating saved but authoritative Roll state failed to refresh:',
        reconciliationError,
      )
      return false
    }
  }

  const mutate = async (data: RatePayload): Promise<RateMutationOutcome> => {
    if (inFlightRequest.current) return inFlightRequest.current

    setIsPending(true)
    setIsError(false)

    const request: Promise<RateMutationOutcome> = (async () => {
      try {
        const result = await protectedRollApi.rate(data)
        if (result?.die_after != null) {
          // The rating response is authoritative for the committed die. Seed
          // it before scoped invalidation so a failed refresh cannot leave
          // the pre-rating die or eligible pool looking current.
          applyCommittedDie(client, result.die_after)
        }
        await applyCache(client, result, { refetchRollResources: false })

        // Write the temporary snooze before refreshing the scoped resources
        // so the published pool already excludes the just-rated
        // below-threshold comic (#4699).
        if (shouldSnoozeAfterRating(data, result?.issues_remaining)) {
          addRollSnooze(data.thread_id)
        }
        clearMatchingPending(data)

        const refreshed = await refreshScoped()
        return { rate: result, refreshed }
      } catch (error: unknown) {
        if (isAuthenticationMutationFailure(error)) {
          try {
            const recovery = await recoverProtectedRollMutation(
              data.thread_id,
              () => protectedRollApi.rate(data),
              undefined,
              protectedRollApi,
              data.issue_id ?? null,
            )
            if (recovery.status === 'retried') {
              if (recovery.value?.die_after != null) {
                applyCommittedDie(client, recovery.value.die_after)
              }
              await applyCache(client, recovery.value, { refetchRollResources: false })
              if (shouldSnoozeAfterRating(data, recovery.value?.issues_remaining)) {
                addRollSnooze(data.thread_id)
              }
              clearMatchingPending(data)
              const refreshed = await refreshScoped()
              return { rate: recovery.value, refreshed }
            }
          } catch (recoveryError: unknown) {
            console.error(
              'Failed to recover rating after authentication expiry:',
              recoveryError,
            )
          }
        }

        if (isAmbiguousNetworkFailure(error)) {
          try {
            const reconciliation = await reconcileAmbiguousRollMutation(
              data.thread_id,
              data.issue_id ?? null,
              protectedRollApi,
            )
            if (reconciliation.committed) {
              clearMatchingPending(data)
              if (shouldSnoozeAfterRating(data, undefined)) {
                // The reconciling snapshot predates the snooze record;
                // refresh again so the pool excludes the comic.
                addRollSnooze(data.thread_id)
                const refreshed = await refreshScoped()
                return { rate: undefined, refreshed }
              }
              const refreshed = await refreshScoped()
              return { rate: undefined, refreshed }
            }
          } catch (reconciliationError: unknown) {
            console.error(
              'Failed to reconcile ambiguous rating result:',
              reconciliationError,
            )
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

  return { mutate, isPending, isError }
}

import { useRef, useState } from 'react'
import type { CacheEffectsApi, ProtectedRollMutationApi, RollBootstrapApi } from '../services/apiTypes'
import { applyCommittedRollDie, applyRatedThreadCache } from '../query/cacheEffects'
import { queryClient } from '../query/queryClient'
import { protectedRollMutationApi } from '../services/protectedRollMutationApi'
import type { RatePayload, RateResponsePayload } from '../types'
import {
  isAmbiguousNetworkFailure,
  isAuthenticationMutationFailure,
  reconcileAmbiguousRollMutation,
  recoverProtectedRollMutation,
  refetchRollScopedResources,
} from './rollMutationReconciliation'
import { addRollSnooze } from '../services/api-roll'
import { RATING_THRESHOLD } from '../pages/RollPage/utils'

/**
 * Whether a committed Roll-offer rating should temporarily snooze its thread
 * so the next roll does not offer it again (#4699).
 */
function shouldSnoozeAfterRating(
  data: RatePayload,
  issuesRemaining: number | undefined,
): boolean {
  if (data.source !== 'roll_offer') return false
  if (!(data.rating < RATING_THRESHOLD)) return false
  if (issuesRemaining !== undefined && issuesRemaining <= 0) return false
  return true
}

export interface RateMutationOutcome {
  rate: RateResponsePayload | undefined
  refreshed: boolean
}

export interface RateDeps {
  protectedApi?: ProtectedRollMutationApi
  bootstrapApi?: RollBootstrapApi
  cacheEffects?: CacheEffectsApi
  queryClientInstance?: typeof queryClient
}

export function useRate(deps: RateDeps = {}) {
  const { protectedApi, cacheEffects, queryClientInstance } = deps
  const protectedRollApi = protectedApi ?? protectedRollMutationApi
  const applyCache = cacheEffects?.applyRatedThreadCache ?? applyRatedThreadCache
  const applyCommittedDie = cacheEffects?.applyCommittedRollDie ?? applyCommittedRollDie
  const client = queryClientInstance ?? queryClient
  const [isPending, setIsPending] = useState(false)
  const [isError, setIsError] = useState(false)
  const inFlightRequest = useRef<Promise<RateMutationOutcome> | null>(null)

  const mutate = async (data: RatePayload): Promise<RateMutationOutcome> => {
    if (inFlightRequest.current) return inFlightRequest.current

    setIsPending(true)
    setIsError(false)

    const request: Promise<RateMutationOutcome> = (async () => {
      try {
        const result = await protectedRollApi.rate(data)
        if (result?.die_after != null) {
          applyCommittedDie(client, result.die_after)
        }
        await applyCache(client, result, { refetchRollBootstrap: false })

        if (shouldSnoozeAfterRating(data, result?.issues_remaining)) {
          addRollSnooze(data.thread_id)
        }

        try {
          await refetchRollScopedResources(client)
          return { rate: result, refreshed: true }
        } catch (reconciliationError: unknown) {
          console.error(
            'Rating saved but authoritative Roll scoped resources failed to refresh:',
            reconciliationError,
          )
          return { rate: result, refreshed: false }
        }
      } catch (error: unknown) {
        if (isAuthenticationMutationFailure(error)) {
          try {
            const recovery = await recoverProtectedRollMutation(
              () => protectedRollApi.rate(data),
              { queryClient: client },
            )
            if (recovery.status === 'retried') {
              if (recovery.value?.die_after != null) {
                applyCommittedDie(client, recovery.value.die_after)
              }
              await applyCache(client, recovery.value, { refetchRollBootstrap: false })
              if (shouldSnoozeAfterRating(data, recovery.value?.issues_remaining)) {
                addRollSnooze(data.thread_id)
              }
              try {
                await refetchRollScopedResources(client)
              } catch (reconciliationError: unknown) {
                console.error(
                  'Rating saved but authoritative Roll scoped resources failed to refresh:',
                  reconciliationError,
                )
              }
              return { rate: recovery.value, refreshed: true }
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
            const reconciliation = await reconcileAmbiguousRollMutation(client)
            if (reconciliation.committed) {
              if (shouldSnoozeAfterRating(data, undefined)) {
                addRollSnooze(data.thread_id)
                await refetchRollScopedResources(client)
              }
              return { rate: undefined, refreshed: true }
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

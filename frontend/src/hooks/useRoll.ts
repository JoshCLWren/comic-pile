import { useCallback } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { rollApi } from '../services/api-roll'
import type { RollApi } from '../services/apiTypes'
import {
  applyCommittedRollDie,
  invalidateAfterRollDieModeUpdate,
  markRollSilentRefresh,
} from '../query/rollCacheEffects'
import { queryClient } from '../query/queryClient'
import { applyRollOfferResponse, refreshRollPoolAfterResult } from '../query/rollOfferCacheEffects'
import { seedRollWriteThrough } from '../query/rollWriteThroughCacheEffects'
import { isAmbiguousNetworkFailure } from './ambiguousNetworkFailure'
import type { RollResponse } from '../types'
import { cast } from '../utils/cast'

/**
 * Submit one Roll / Roll Again offer, replaying its idempotency key once when
 * the response was lost. The offer client keeps the unanswered key, so the
 * replay returns the stored offer (and its passed series, which the client
 * writes into the browser snooze cookie) instead of rolling again: one snooze,
 * one die step, even when the first response never arrived (#6029).
 */
async function offerWithLostResponseReplay(submit: () => Promise<RollResponse>): Promise<RollResponse> {
  try {
    return await submit()
  } catch (error: unknown) {
    if (!isAmbiguousNetworkFailure(error)) throw error
    return submit()
  }
}

function getRollApi(api?: RollApi): RollApi {
  return api ?? rollApi
}

/** The offer client adds the passed series to the public Roll response. */
type RollOfferResult = RollResponse & { snoozed_thread_id?: number | null }

export function useRoll(api?: RollApi) {
  const rollApiInstance = getRollApi(api)
  // The offer writes into the provided cache, the one the result screen reads.
  const client = useQueryClient()
  const refreshPoolAfterResult = useCallback(() => refreshRollPoolAfterResult(client), [client])
  const mutation = useMutation({
    mutationFn: (expectedPendingThreadId?: number) =>
      offerWithLostResponseReplay(() => rollApiInstance.roll(expectedPendingThreadId)),
    onSuccess: (response) => {
      // The offer carries the committed die, the roll event and the result
      // view, so it writes them into the cache and reads nothing before the
      // result shows (#7511). The pool read runs once the result is visible.
      applyRollOfferResponse(client, response)
      // A roll that passed no series leaves the pool unchanged. Mark that write
      // so the board can hold its last faces while the reads refresh instead of
      // replacing them with a status screen (#6107). A snoozing roll changes the
      // pool and deliberately gets no marker, so stale faces stay withheld.
      // SAFETY: the offer client returns this extra field; the shared RollApi
      // type keeps the narrower contract for non-offer callers.
      const passedSeries = cast<RollOfferResult>(response).snoozed_thread_id
      if (passedSeries == null) markRollSilentRefresh(client)
    },
  })

  return {
    mutate: mutation.mutateAsync,
    /** The one pool read after the result shows (#7511). Stable per client. */
    refreshPoolAfterResult,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

export function useSetDie(api?: RollApi) {
  const rollApiInstance = getRollApi(api)
  const mutation = useMutation({
    mutationFn: (die: number) => rollApiInstance.setDie(die),
    onSuccess: async (_response, die) => {
      applyCommittedRollDie(queryClient, die)
      await invalidateAfterRollDieModeUpdate(queryClient)
    },
  })

  return {
    mutate: mutation.mutateAsync,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

/**
 * Server-side Roll unsnooze (#4589). The write goes through `useMutation`; the
 * cache effects live in `onSuccess` and refresh both the bootstrap and the
 * scoped die state, because unsnoozing the latest snooze reverts the die.
 */
export function useUnsnooze(api?: RollApi) {
  const rollApiInstance = getRollApi(api)
  const mutation = useMutation({
    mutationFn: (threadId: number) => rollApiInstance.unsnooze(threadId),
    onSuccess: async (response) => {
      applyCommittedRollDie(queryClient, response.die_size)
      // The reply carries the restored pool; read it again only when it
      // cannot be used (#7513). Cache refresh must never fail the mutation.
      try {
        if (await seedRollWriteThrough(queryClient, response)) return
        await invalidateAfterRollDieModeUpdate(queryClient)
      } catch {
        // The server committed the unsnooze; a cache refresh can retry later.
      }
    },
  })

  return {
    mutate: mutation.mutateAsync,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

export function useResetDice(api?: RollApi) {
  const rollApiInstance = getRollApi(api)
  const mutation = useMutation({
    mutationFn: () => rollApiInstance.reset(),
    onSuccess: async (response) => {
      applyCommittedRollDie(queryClient, response.die)
      await invalidateAfterRollDieModeUpdate(queryClient)
    },
  })

  return {
    mutate: mutation.mutateAsync,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

export function useReroll(api?: RollApi) {
  const rollApiInstance = getRollApi(api)
  const client = useQueryClient()
  const refreshPoolAfterResult = useCallback(() => refreshRollPoolAfterResult(client), [client])
  const mutation = useMutation({
    mutationFn: (expectedPendingThreadId?: number) =>
      offerWithLostResponseReplay(() => rollApiInstance.reroll(expectedPendingThreadId)),
    onSuccess: async (response) => {
      // Same as a first roll: the result shows from the offer alone (#7511).
      applyRollOfferResponse(client, response)
      // A snoozing offer also returns the pool it committed (#7513).
      try {
        await seedRollWriteThrough(client, response)
      } catch {
        // The server committed the reroll; cache refresh can follow later.
      }
    },
  })

  return {
    mutate: mutation.mutateAsync,
    /** The one pool read after the result shows (#7511). Stable per client. */
    refreshPoolAfterResult,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

import { useMutation } from '@tanstack/react-query'
import { rollApi } from '../services/api-roll'
import type { RollApi } from '../services/apiTypes'
import {
  applyCommittedRollDie,
  invalidateAfterRollDieModeUpdate,
  markRollSilentRefresh,
} from '../query/rollCacheEffects'
import { queryClient } from '../query/queryClient'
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
  const mutation = useMutation({
    mutationFn: (expectedPendingThreadId?: number) =>
      offerWithLostResponseReplay(() => rollApiInstance.roll(expectedPendingThreadId)),
    onSuccess: (response) => {
      // Roll Again commits the stepped die; publish it before the refetch so a
      // slow or failed die-state read can never show the pre-roll die (#6029).
      applyCommittedRollDie(queryClient, response.die_size)
      // A roll that passed no series leaves the pool unchanged. Mark that write
      // so the board can hold its last faces while the reads refresh instead of
      // replacing them with a status screen (#6107). A snoozing roll changes the
      // pool and deliberately gets no marker, so stale faces stay withheld.
      // SAFETY: the offer client returns this extra field; the shared RollApi
      // type keeps the narrower contract for non-offer callers.
      const passedSeries = cast<RollOfferResult>(response).snoozed_thread_id
      if (passedSeries == null) markRollSilentRefresh(queryClient)
      // The Rust offer moves the event-derived die and pending pointer, so the
      // retained bootstrap projection must refresh instead of showing the
      // pre-roll die until the next navigation. The landed comic renders from
      // the committed response; the refresh reconciles in the background and
      // never delays the result (#7492). Its query error state is Roll's retry
      // surface, so the background rejection adds nothing here.
      void invalidateAfterRollDieModeUpdate(queryClient).catch(() => undefined)
    },
  })

  return {
    mutate: mutation.mutateAsync,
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
      await invalidateAfterRollDieModeUpdate(queryClient)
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
  const mutation = useMutation({
    mutationFn: (expectedPendingThreadId?: number) =>
      offerWithLostResponseReplay(() => rollApiInstance.reroll(expectedPendingThreadId)),
    onSuccess: (response) => {
      applyCommittedRollDie(queryClient, response.die_size)
      // Roll Again's next comic renders from the offer response; the scoped
      // pool reads reconcile in the background instead of holding the landing
      // sequence for seconds (#7492). A failed read stays visible through the
      // query error state Roll already retries from.
      void invalidateAfterRollDieModeUpdate(queryClient).catch(() => undefined)
    },
  })

  return {
    mutate: mutation.mutateAsync,
    isPending: mutation.isPending,
    isError: mutation.isError,
  }
}

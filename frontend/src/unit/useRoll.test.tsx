import { type ReactNode } from 'react'
import { act, renderHook } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { MockInstance } from 'vitest'
import {
  useDismissPending,
  useReroll,
  useRoll,
  useSetDie,
} from '../hooks/useRoll'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { rollApi } from '../services/api-roll'
import type { RollApi } from '../services/apiTypes'
import { cast } from '../utils/cast'

/**
 * The hooks take their Roll client as an argument, so each test injects a
 * client whose network methods are spies and keeps every other method real.
 * The cache effects are the real ones, observed on the shared query client
 * that the hooks write to.
 */
type RollOffer = Awaited<ReturnType<RollApi['roll']>>

const roll = vi.fn<RollApi['roll']>()
const reroll = vi.fn<RollApi['reroll']>()
const dismissPending = vi.fn<RollApi['dismissPending']>()
const setDie = vi.fn<RollApi['setDie']>()
const fakeRollApi: RollApi = { ...rollApi, roll, reroll, dismissPending, setDie }

let invalidateSpy: MockInstance<typeof queryClient.invalidateQueries>

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

/** Build an offer response; only the fields named in each test are read. */
function offer(fields: { die_size?: number; snoozed_thread_id?: number | null } = {}): RollOffer {
  // SAFETY: the hooks read only die_size and the offer client's
  // snoozed_thread_id from a Roll response; the rest is never inspected.
  return cast<RollOffer>(fields)
}

async function setupMutation<TReturn>(
  hook: () => { mutate: () => Promise<TReturn> },
): Promise<void>
async function setupMutation<TArg, TReturn>(
  hook: () => { mutate: (args: TArg) => Promise<TReturn> },
  args: TArg,
): Promise<void>
async function setupMutation<TArg, TReturn>(
  hook: () => { mutate: (args?: TArg) => Promise<TReturn> },
  args?: TArg,
): Promise<void> {
  const { result } = renderHook(() => hook(), { wrapper })

  await act(async () => {
    // SAFETY: Generic test harness forwards the typed args to the hook's mutate; cast is safe because args match the mutation contract.
    await result.current.mutate(cast<Parameters<typeof result.current.mutate>[0]>(args))
  })
}

/** How many times the die-state read was invalidated after a die command. */
function dieStateRefreshes(): number {
  return invalidateSpy.mock.calls.filter(([filters]) =>
    JSON.stringify(filters?.queryKey) === JSON.stringify(queryKeys.roll.dieState()) && filters?.exact === true,
  ).length
}

function committedDie(): number | undefined {
  return queryClient.getQueryData<{ die: number }>(queryKeys.roll.dieState())?.die
}

beforeEach(() => {
  queryClient.clear()
  roll.mockReset().mockResolvedValue(offer())
  reroll.mockReset().mockResolvedValue(offer())
  dismissPending.mockReset().mockResolvedValue(undefined)
  setDie.mockReset().mockResolvedValue(undefined)
  invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries')
})

afterEach(() => {
  invalidateSpy.mockRestore()
  queryClient.clear()
})

it('calls roll mutation', async () => {
  await setupMutation(() => useRoll(fakeRollApi), undefined)
  expect(roll).toHaveBeenCalled()
})

it('calls dismiss pending mutation', async () => {
  await setupMutation(() => useDismissPending(fakeRollApi), undefined)
  expect(dismissPending).toHaveBeenCalled()
})

it('calls set die mutation', async () => {
  await setupMutation(() => useSetDie(fakeRollApi), 12)
  expect(setDie).toHaveBeenCalledWith(12)
})

it('refreshes the die and eligible pool after reroll has updated browser snoozes', async () => {
  await setupMutation(() => useReroll(fakeRollApi), undefined)
  expect(reroll).toHaveBeenCalled()
  expect(dieStateRefreshes()).toBe(1)
  expect(invalidateSpy).toHaveBeenCalledWith(
    expect.objectContaining({ queryKey: queryKeys.roll.eligibleIssueIdsAll() }),
  )
})

it('forwards the expected pending series when reconciling a reroll', async () => {
  await setupMutation(() => useReroll(fakeRollApi), 7)
  expect(reroll).toHaveBeenCalledWith(7)
})

it('seeds the committed die from the write before the refetch (#6029)', async () => {
  reroll.mockResolvedValueOnce(offer({ die_size: 8 }))
  await setupMutation(() => useReroll(fakeRollApi), undefined)
  expect(committedDie()).toBe(8)

  await setupMutation(() => useSetDie(fakeRollApi), 12)
  expect(committedDie()).toBe(12)
})

it('marks only a roll with no passed series for a silent pool refresh (#6107)', async () => {
  roll.mockResolvedValueOnce(offer({ die_size: 6, snoozed_thread_id: null }))
  await setupMutation(() => useRoll(fakeRollApi), undefined)
  expect(queryClient.getQueryData(queryKeys.roll.silentRefreshAt())).not.toBeUndefined()

  queryClient.removeQueries({ queryKey: queryKeys.roll.silentRefreshAt(), exact: true })
  roll.mockResolvedValueOnce(offer({ die_size: 8, snoozed_thread_id: 1 }))
  await setupMutation(() => useRoll(fakeRollApi), undefined)
  expect(queryClient.getQueryData(queryKeys.roll.silentRefreshAt())).toBeUndefined()
})

it('replays a Roll Again whose committed response was lost, once (#6029)', async () => {
  const lost = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
  roll.mockReset()
  roll
    .mockRejectedValueOnce(lost)
    .mockResolvedValueOnce(offer({ die_size: 8 }))
  await setupMutation(() => useRoll(fakeRollApi), undefined)
  // The offer client reuses the unanswered key, so the second call is a replay
  // of the committed offer, not a second roll.
  expect(roll).toHaveBeenCalledTimes(2)
  expect(committedDie()).toBe(8)
})

it('does not replay a Roll Again the server rejected (#6029)', async () => {
  const rejected = Object.assign(new Error('Request failed with status code 409'), { response: { status: 409 } })
  roll.mockReset()
  roll.mockRejectedValueOnce(rejected)
  const { result } = renderHook(() => useRoll(fakeRollApi), { wrapper })
  await act(async () => {
    await expect(result.current.mutate()).rejects.toBe(rejected)
  })
  expect(roll).toHaveBeenCalledTimes(1)
  expect(dieStateRefreshes()).toBe(0)
})

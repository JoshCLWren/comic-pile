import { type ReactNode } from 'react'
import { act, renderHook } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, expect, it, vi } from 'vitest'
import {
  useDismissPending,
  useReroll,
  useRoll,
  useSetDie,
} from '../hooks/useRoll'
import { rollApi } from '../services/api-roll'
import { cast } from '../utils/cast'
import {
  applyCommittedRollDie,
  invalidateAfterRollDieModeUpdate,
  markRollSilentRefresh,
} from '../query/rollCacheEffects'

vi.mock('../query/rollCacheEffects', () => ({
  invalidateAfterRollDieModeUpdate: vi.fn().mockResolvedValue(undefined),
  applyCommittedRollDie: vi.fn(),
  markRollSilentRefresh: vi.fn(),
}))

function wrapper({ children }: { children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}

vi.mock('../services/api-roll', () => ({
  rollApi: {
    roll: vi.fn(),
    dismissPending: vi.fn(),
    setDie: vi.fn(),
    reroll: vi.fn(),
  },
}))

const mockedRollApi = vi.mocked(rollApi)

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

beforeEach(() => {
  // SAFETY: Mocked roll payload is not inspected by the assertions; empty object satisfies the success path shape.
  mockedRollApi.roll.mockResolvedValue(cast<Awaited<ReturnType<typeof mockedRollApi.roll>>>({}))
  // SAFETY: dismissPending resolves void; undefined is the expected value.
  mockedRollApi.dismissPending.mockResolvedValue(cast<Awaited<ReturnType<typeof mockedRollApi.dismissPending>>>(undefined))
  // SAFETY: setDie resolves void; undefined matches the mocked resolution.
  mockedRollApi.setDie.mockResolvedValue(cast<Awaited<ReturnType<typeof mockedRollApi.setDie>>>(undefined))
  // SAFETY: reroll mock returns an empty roll success shape that the test does not inspect.
  mockedRollApi.reroll.mockResolvedValue(cast<Awaited<ReturnType<typeof mockedRollApi.reroll>>>({}))
})

it('calls roll mutation', async () => {
  await setupMutation(useRoll, undefined)
  expect(mockedRollApi.roll).toHaveBeenCalled()
})

it('calls dismiss pending mutation', async () => {
  await setupMutation(useDismissPending, undefined)
  expect(mockedRollApi.dismissPending).toHaveBeenCalled()
})

it('calls set die mutation', async () => {
  await setupMutation(useSetDie, 12)
  expect(mockedRollApi.setDie).toHaveBeenCalledWith(12)
})

it('refreshes the die and eligible pool after reroll has updated browser snoozes', async () => {
  vi.mocked(invalidateAfterRollDieModeUpdate).mockClear()
  await setupMutation(useReroll, undefined)
  expect(mockedRollApi.reroll).toHaveBeenCalled()
  expect(invalidateAfterRollDieModeUpdate).toHaveBeenCalledTimes(1)
})

it('forwards the expected pending series when reconciling a reroll', async () => {
  await setupMutation(useReroll, 7)
  expect(mockedRollApi.reroll).toHaveBeenCalledWith(7)
})

it('seeds the committed die from the write before the refetch (#6029)', async () => {
  vi.mocked(applyCommittedRollDie).mockClear()
  // SAFETY: only die_size is read from the reroll response here.
  mockedRollApi.reroll.mockResolvedValueOnce(cast<Awaited<ReturnType<typeof mockedRollApi.reroll>>>({ die_size: 8 }))
  await setupMutation(useReroll, undefined)
  expect(applyCommittedRollDie).toHaveBeenCalledWith(expect.anything(), 8)

  vi.mocked(applyCommittedRollDie).mockClear()
  await setupMutation(useSetDie, 12)
  expect(applyCommittedRollDie).toHaveBeenCalledWith(expect.anything(), 12)
})

it('marks only a roll with no passed series for a silent pool refresh (#6107)', async () => {
  vi.mocked(markRollSilentRefresh).mockClear()
  // SAFETY: only the snooze identity is read from these mocked offer responses.
  mockedRollApi.roll.mockResolvedValueOnce(cast<Awaited<ReturnType<typeof mockedRollApi.roll>>>({
    die_size: 6,
    snoozed_thread_id: null,
  }))
  await setupMutation(useRoll, undefined)
  expect(markRollSilentRefresh).toHaveBeenCalledTimes(1)

  mockedRollApi.roll.mockResolvedValueOnce(cast<Awaited<ReturnType<typeof mockedRollApi.roll>>>({
    die_size: 8,
    snoozed_thread_id: 1,
  }))
  await setupMutation(useRoll, undefined)
  expect(markRollSilentRefresh).toHaveBeenCalledTimes(1)
})

it('replays a Roll Again whose committed response was lost, once (#6029)', async () => {
  const lost = Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })
  mockedRollApi.roll.mockReset()
  mockedRollApi.roll
    .mockRejectedValueOnce(lost)
    // SAFETY: only die_size is read from the replayed offer.
    .mockResolvedValueOnce(cast<Awaited<ReturnType<typeof mockedRollApi.roll>>>({ die_size: 8 }))
  await setupMutation(useRoll, undefined)
  // The offer client reuses the unanswered key, so the second call is a replay
  // of the committed offer, not a second roll.
  expect(mockedRollApi.roll).toHaveBeenCalledTimes(2)
})

it('does not replay a Roll Again the server rejected (#6029)', async () => {
  const rejected = Object.assign(new Error('Request failed with status code 409'), { response: { status: 409 } })
  mockedRollApi.roll.mockReset()
  mockedRollApi.roll.mockRejectedValueOnce(rejected)
  const { result } = renderHook(() => useRoll(), { wrapper })
  await act(async () => {
    await expect(result.current.mutate()).rejects.toBe(rejected)
  })
  expect(mockedRollApi.roll).toHaveBeenCalledTimes(1)
})

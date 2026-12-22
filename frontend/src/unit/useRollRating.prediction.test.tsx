import { act, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import api from '../services/api'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'
import { affinityInsufficientHistory } from './affinityFixtures'
import { ACTIVE_THREAD, THREAD_METADATA, mockRateMutation, renderUseRollRating } from './testUtils/rollRatingHarness'

const AFFINITY = '/api/v2/issues/100/affinity'
const originalAdapter = api.defaults.adapter

let ledger: NetworkLedger
let affinityReply: LedgerResponse | Promise<LedgerResponse>

function sent(path: string): number {
  return ledger.requests().filter((request) => request.path === path).length
}

beforeEach(() => {
  localStorage.clear()
  affinityReply = { data: affinityInsufficientHistory(100) }
  ledger = installNetworkLedger(api, {
    handlers: {
      [`GET ${AFFINITY}`]: () => affinityReply,
    },
  })
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

describe('rating starts at the prediction (#7751)', () => {
  it('entering a fresh rating session starts at the 3.5 floor', async () => {
    const { result, state } = renderUseRollRating({ rating: 5 })

    await act(async () => {
      await result.current.enterRatingView(ACTIVE_THREAD.id, null, THREAD_METADATA)
    })

    expect(state.setRating).toHaveBeenCalledWith(3.5)
  })

  it('a slow prediction leaves the 3.5 floor usable while it is in flight', async () => {
    let release!: (reply: LedgerResponse) => void
    affinityReply = new Promise<LedgerResponse>((resolve) => { release = resolve })
    mockRateMutation.mutate.mockClear()
    const { result } = renderUseRollRating({ isRatingView: true, rating: 3.5 })

    await waitFor(() => expect(sent(AFFINITY)).toBe(1))
    expect(result.current.prediction).toBeUndefined()
    expect(result.current.predictionIsPending).toBe(true)
    expect(result.current.predictedRating).toBeNull()

    // The reader can save the floor while the prediction is still slow.
    await act(async () => { await result.current.handleSubmitRating(false) })
    expect(mockRateMutation.mutate).toHaveBeenCalledWith(expect.objectContaining({ rating: 3.5 }))

    await act(async () => {
      release({ data: affinityInsufficientHistory(100) })
      await Promise.resolve()
    })
  })

  it('a prediction that resolves before a pick replaces the floor', async () => {
    let release!: (reply: LedgerResponse) => void
    affinityReply = new Promise<LedgerResponse>((resolve) => { release = resolve })
    const { result, state } = renderUseRollRating({ isRatingView: true, rating: 3.5 })

    await waitFor(() => expect(sent(AFFINITY)).toBe(1))
    await act(async () => {
      release({ data: { ...affinityInsufficientHistory(100), status: 'ready', estimate: 4.36 } })
      await Promise.resolve()
    })

    await waitFor(() => expect(result.current.predictedRating).toBe(4.5))
    expect(state.setRating).toHaveBeenCalledWith(4.5)
  })

  it('a late prediction never overwrites a value the reader already picked', async () => {
    let release!: (reply: LedgerResponse) => void
    affinityReply = new Promise<LedgerResponse>((resolve) => { release = resolve })
    const { result, state } = renderUseRollRating({ isRatingView: true, rating: 3.5 })

    await waitFor(() => expect(sent(AFFINITY)).toBe(1))
    act(() => { result.current.updateRatingUI('2.0') })
    expect(state.setRating).toHaveBeenLastCalledWith(2)

    await act(async () => {
      release({ data: { ...affinityInsufficientHistory(100), status: 'ready', estimate: 4.36 } })
      await Promise.resolve()
    })
    await waitFor(() => expect(result.current.predictedRating).toBe(4.5))

    expect(state.setRating).not.toHaveBeenCalledWith(4.5)
    expect(state.setRating).toHaveBeenLastCalledWith(2)
  })

  it('a failed prediction keeps the floor', async () => {
    affinityReply = { status: 503, data: { detail: 'affinity unavailable' } }
    const { result, state } = renderUseRollRating({ isRatingView: true, rating: 3.5 })

    await waitFor(() => expect(result.current.predictionIsError).toBe(true))
    expect(result.current.predictedRating).toBeNull()
    expect(state.setRating).not.toHaveBeenCalled()
  })

  it('an insufficient prediction keeps the floor', async () => {
    affinityReply = { data: affinityInsufficientHistory(100) }
    const { result, state } = renderUseRollRating({ isRatingView: true, rating: 3.5 })

    await waitFor(() => expect(result.current.prediction).toBeDefined())
    expect(result.current.predictedRating).toBeNull()
    expect(state.setRating).not.toHaveBeenCalled()
  })
})

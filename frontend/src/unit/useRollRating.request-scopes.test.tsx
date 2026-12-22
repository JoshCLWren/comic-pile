import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { RateMutationOutcome } from '../hooks/useRate'
import { useRollRating } from '../pages/RollPage/useRollRating'
import api from '../services/api'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'
import type { RollPageState, RollPageStateSetters } from '../pages/RollPage/useRollPageState'
import type { RatingThread, ThreadMetadata } from '../pages/RollPage/types'
import {
  readRollPendingSelection,
  useRollPendingSelectionController,
  writeRollPendingSelection,
  type RollPendingSelectionController,
} from '../state/rollPendingSelection'
import { affinityInsufficientHistory } from './affinityFixtures'

const READING_ORDERS = '/api/v2/threads/1/readingOrders'
const CONNECTIONS = '/api/v2/threads/1/connections'
const AFFINITY = '/api/v2/issues/100/affinity'
const originalAdapter = api.defaults.adapter

let ledger: NetworkLedger
let readingOrdersReply: LedgerResponse
let connectionsReply: LedgerResponse
let affinityReply: LedgerResponse | Promise<LedgerResponse>

function sent(path: string): number {
  return ledger.requests().filter((request) => request.path === path).length
}

const ACTIVE_THREAD: RatingThread = {
  id: 1,
  title: 'Saga',
  issues_remaining: 5,
  total_issues: 10,
  queue_position: 0,
  issue_id: 100,
}

const THREAD_METADATA: ThreadMetadata = {
  title: 'Test Thread',
  id: 1,
  thread_id: 1,
  issues_remaining: 5,
  queue_position: 1,
}

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return function Wrapper({ children }: { children: React.ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

function mockState(overrides: Partial<RollPageState & RollPageStateSetters> = {}): RollPageState & RollPageStateSetters {
  return {
    isRolling: false,
    rolledResult: null,
    selectedThreadId: null,
    isOverrideOpen: false,
    overrideThreadId: '',
    overrideErrorMessage: '',
    snoozedExpanded: false,
    isDieModalOpen: false,
    isSetCurrentIssueOpen: false,
    selectedThread: null,
    isActionSheetOpen: false,
    isDirectReadOpen: false,
    activeRatingThread: null,
    showMigrationDialog: false,
    threadToMigrate: null,
    showSimpleMigration: false,
    isRatingView: false,
    isShuffleOpen: false,
    shuffleError: '',
    rating: 3.0,
    errorMessage: '',
    suppressPendingAutoOpenRef: { current: false },
    rollIntervalRef: { current: null },
    rollTimeoutRef: { current: null },
    setIsRolling: vi.fn(),
    setRolledResult: vi.fn(),
    setSelectedThreadId: vi.fn(),
    setIsOverrideOpen: vi.fn(),
    setOverrideThreadId: vi.fn(),
    setOverrideErrorMessage: vi.fn(),
    setSnoozedExpanded: vi.fn(),
    setIsDieModalOpen: vi.fn(),
    setIsSetCurrentIssueOpen: vi.fn(),
    setSelectedThread: vi.fn(),
    setIsActionSheetOpen: vi.fn(),
    setIsDirectReadOpen: vi.fn(),
    setActiveRatingThread: vi.fn(),
    setShowMigrationDialog: vi.fn(),
    setThreadToMigrate: vi.fn(),
    setShowSimpleMigration: vi.fn(),
    setIsRatingView: vi.fn(),
    setIsShuffleOpen: vi.fn(),
    setShuffleError: vi.fn(),
    setRating: vi.fn(),
    setErrorMessage: vi.fn(),
    ...overrides,
  }
}

const mockRateMutation = { mutate: vi.fn().mockResolvedValue({ rate: undefined, bootstrap: null }), isPending: false }
const mockRefetchBootstrap = vi.fn().mockResolvedValue(undefined)

function renderUseRollRating(
  stateOverrides: Partial<RollPageState & RollPageStateSetters> = {},
  paramsOverrides: Partial<Parameters<typeof useRollRating>[0]> = {},
) {
  const state = mockState({ activeRatingThread: ACTIVE_THREAD, ...stateOverrides })
  let controller: RollPendingSelectionController | null = null
  const { result, rerender } = renderHook(
    () => {
      controller = useRollPendingSelectionController(1)
      return useRollRating({
        state,
        rateMutation: mockRateMutation,
        refetchRollPool: mockRefetchBootstrap,
        pendingSelection: controller,
        ...paramsOverrides,
      })
    },
    { wrapper: createWrapper() },
  )
  return {
    result,
    state,
    rerender,
    getController: () => {
      if (!controller) throw new Error('pending-selection controller was not captured')
      return controller
    },
  }
}

beforeEach(() => {
  localStorage.clear()
  readingOrdersReply = { data: { reading_orders: [] } }
  connectionsReply = { data: { thread_id: ACTIVE_THREAD.id, connected_threads: [] } }
  affinityReply = { data: affinityInsufficientHistory(100) }
  ledger = installNetworkLedger(api, {
    handlers: {
      [`GET ${READING_ORDERS}`]: () => readingOrdersReply,
      [`GET ${CONNECTIONS}`]: () => connectionsReply,
      [`GET ${AFFINITY}`]: () => affinityReply,
    },
  })
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

it('fresh rating entry triggers none of reader context, reading orders, or connected threads', async () => {
  const { result } = renderUseRollRating()

  expect(result.current.readerContextRequested).toBe(false)
  expect(result.current.readingContextRequested).toBe(false)
  expect(result.current.readingBoundariesRequested).toBe(false)

  // Let any effect/query scheduling settle before asserting the network stayed quiet.
  await act(async () => { await Promise.resolve() })
  expect(sent(READING_ORDERS)).toBe(0)
  expect(sent(CONNECTIONS)).toBe(0)
})

it('requesting Reading Context fetches reading orders and connected threads exactly once', async () => {
  const { result } = renderUseRollRating()

  act(() => { result.current.fetchReadingContext(ACTIVE_THREAD.id) })

  expect(result.current.readingContextRequested).toBe(true)
  expect(result.current.readingBoundariesRequested).toBe(false)
  expect(result.current.readerContextRequested).toBe(true)

  await waitFor(() => expect(sent(READING_ORDERS)).toBe(1))
  await waitFor(() => expect(sent(CONNECTIONS)).toBe(1))
  expect(sent(READING_ORDERS)).toBe(1)
  expect(sent(CONNECTIONS)).toBe(1)
})

it('requesting Reading Boundaries alone fetches no reading orders and no connected threads', async () => {
  const { result } = renderUseRollRating()

  act(() => { result.current.fetchReadingBoundaries() })

  expect(result.current.readingBoundariesRequested).toBe(true)
  expect(result.current.readingContextRequested).toBe(false)
  expect(result.current.readerContextRequested).toBe(false)

  await act(async () => { await Promise.resolve() })
  expect(sent(READING_ORDERS)).toBe(0)
  expect(sent(CONNECTIONS)).toBe(0)
})

it('requesting one surface does not mark the other surface requested', async () => {
  const { result } = renderUseRollRating()

  act(() => { result.current.fetchReadingContext(ACTIVE_THREAD.id) })
  expect(result.current.readingBoundariesRequested).toBe(false)

  act(() => { result.current.fetchReadingBoundaries() })
  expect(result.current.readingContextRequested).toBe(true)

  const second = renderUseRollRating()
  act(() => { second.result.current.fetchReadingBoundaries() })
  expect(second.result.current.readingContextRequested).toBe(false)
})

it('the shared reader-context flag stays false until a surface is requested', async () => {
  const { result } = renderUseRollRating()
  expect(result.current.readerContextRequested).toBe(false)

  act(() => { result.current.fetchReadingContext(ACTIVE_THREAD.id) })
  expect(result.current.readerContextRequested).toBe(true)
})

it('request state and its fetches reset when entering a new rating view', async () => {
  const { result } = renderUseRollRating()

  act(() => { result.current.fetchReadingContext(ACTIVE_THREAD.id) })
  await waitFor(() => expect(sent(READING_ORDERS)).toBe(1))

  await act(async () => {
    await result.current.enterRatingView(ACTIVE_THREAD.id, null, THREAD_METADATA)
  })

  expect(result.current.readingContextRequested).toBe(false)
  expect(result.current.readingBoundariesRequested).toBe(false)
  expect(result.current.readerContextRequested).toBe(false)

  await act(async () => { await Promise.resolve() })
  expect(sent(READING_ORDERS)).toBe(1)
  expect(sent(CONNECTIONS)).toBe(1)
})

it('a failed reading-orders request stays local and leaves rating actions usable', async () => {
  readingOrdersReply = { status: 503, data: { detail: 'reading orders unavailable' } }
  const setErrorMessage = vi.fn()
  const { result } = renderUseRollRating({ setErrorMessage })

  act(() => { result.current.fetchReadingContext(ACTIVE_THREAD.id) })

  await waitFor(() => expect(result.current.readingOrdersIsError).toBe(true))
  expect(result.current.readingOrdersError?.message).toBe('Request failed with status code 503')
  expect(result.current.readingOrdersIsLoading).toBe(false)
  expect(result.current.connectedThreadsError).toBeNull()

  // The failure stays on the optional surface and never reaches the shared
  // rating error channel used by Save/Snooze/Skip/Cancel.
  expect(setErrorMessage).not.toHaveBeenCalled()

  // Rating and completion actions remain callable after the optional failure.
  mockRefetchBootstrap.mockClear()
  await act(async () => { await result.current.handleSubmitRating(false) })
  await act(async () => { await result.current.handleCancelRating() })
  expect(mockRateMutation.mutate).toHaveBeenCalled()
  // Cancel is a local browser-selection clear (#6493): no Bootstrap refetch.
  expect(mockRefetchBootstrap).not.toHaveBeenCalled()
  // Those actions only ever clear the channel; the optional failure never wrote to it.
  for (const call of setErrorMessage.mock.calls) {
    expect(call[0]).not.toContain('status code 503')
  }
})

it('a failed connected-threads request stays local', async () => {
  connectionsReply = { status: 503, data: { detail: 'connected threads unavailable' } }
  const { result } = renderUseRollRating()

  act(() => { result.current.fetchReadingContext(ACTIVE_THREAD.id) })

  await waitFor(() => expect(result.current.connectedThreadsIsError).toBe(true))
  expect(result.current.connectedThreadsError?.message).toBe('Request failed with status code 503')
  expect(result.current.connectedThreadsIsLoading).toBe(false)
  expect(result.current.readingOrdersError).toBeNull()
})

it('optional reading-detail state is not requested before the user asks for it', () => {
  const { result } = renderUseRollRating()

  expect(result.current.readingOrdersIsLoading).toBe(false)
  expect(result.current.connectedThreadsIsLoading).toBe(false)
  expect(result.current.readingOrdersIsError).toBe(false)
  expect(result.current.connectedThreadsIsError).toBe(false)
})

it('keeps the already-loaded rating card cover in the post-rate state', async () => {
  const coverUrl = 'https://images.example.test/saga-100.jpg'
  const { result } = renderUseRollRating({}, { coverUrl })

  await act(async () => { await result.current.handleSubmitRating(false) })

  expect(result.current.lastRated).toMatchObject({
    title: 'Saga',
    rating: 3,
    coverUrl,
  })
  expect(result.current.clearLastRated).toBeTypeOf('function')
})

it('keeps the cover when a simple migration completes the rating', async () => {
  const coverUrl = 'https://images.example.test/saga-100.jpg'
  const { result } = renderUseRollRating({}, { coverUrl })

  await act(async () => { await result.current.handleSimpleMigrationComplete('7') })

  expect(result.current.lastRated).toMatchObject({
    title: 'Saga',
    issueNumber: '7',
    coverUrl,
  })
})

it('migration completion refreshes Roll state and keeps the offered rating target', async () => {
  mockRefetchBootstrap.mockClear()
  mockRateMutation.mutate.mockClear()
  const offered = { ...ACTIVE_THREAD, id: 7, issue_id: 777, issue_number: '7', next_issue_id: 778 }
  const { result, state } = renderUseRollRating({ threadToMigrate: offered })
  const migratedThread = {
    id: 7,
    title: 'Saga',
    total_issues: 12,
    issues_remaining: 5,
    reading_progress: 'in_progress',
    queue_position: 3,
    next_unread_issue_id: 900,
    next_unread_issue_number: '8',
  }

  await act(async () => {
    // SAFETY: this fixture supplies the Thread fields handleMigrationComplete reads (id, frontier numbers and progress counters); the cast avoids importing the full generated wire type into a hook test.
    await result.current.handleMigrationComplete(migratedThread as never)
  })

  // Roll state is re-read from the server after the v2 migration writes.
  expect(mockRefetchBootstrap).toHaveBeenCalledTimes(1)
  expect(state.setShowMigrationDialog).toHaveBeenCalledWith(false)
  expect(state.setThreadToMigrate).toHaveBeenCalledWith(null)
  expect(state.setIsRatingView).toHaveBeenCalledWith(true)
  expect(state.setRating).toHaveBeenCalledWith(3.5)
  expect(state.setActiveRatingThread).toHaveBeenCalledWith(expect.objectContaining({
    id: 7,
    issues_remaining: 5,
    reading_progress: 'in_progress',
    queue_position: 3,
    // The Roll offer, not the new frontier, stays the issue to be rated.
    issue_id: 777,
    issue_number: '7',
    next_issue_id: 778,
  }))
  // Migration does not auto-rate or step the die; those remain explicit actions.
  expect(mockRateMutation.mutate).not.toHaveBeenCalled()
  expect(sent(READING_ORDERS)).toBe(0)
  expect(sent(CONNECTIONS)).toBe(0)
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

describe('rating submission guards', () => {
  it('never submits while no rating is picked', async () => {
    mockRateMutation.mutate.mockClear()
    const { result } = renderUseRollRating({ rating: null })

    await act(async () => { await result.current.handleSubmitRating(false) })

    expect(mockRateMutation.mutate).not.toHaveBeenCalled()
  })

  it('submits exactly the picked value', async () => {
    mockRateMutation.mutate.mockClear()
    const { result } = renderUseRollRating({ rating: 4.5 })

    await act(async () => { await result.current.handleSubmitRating(false) })

    expect(mockRateMutation.mutate).toHaveBeenCalledTimes(1)
    expect(mockRateMutation.mutate).toHaveBeenCalledWith(expect.objectContaining({ rating: 4.5 }))
  })

  it('a migration completion cannot submit an unpicked rating', async () => {
    mockRateMutation.mutate.mockClear()
    const { result } = renderUseRollRating({ rating: null })

    await act(async () => { await result.current.handleSimpleMigrationComplete('7') })

    expect(mockRateMutation.mutate).not.toHaveBeenCalled()
  })
})

describe('browser pending selection lifetime through rating (#6493)', () => {
  function seedPending(issueId = ACTIVE_THREAD.issue_id ?? 100) {
    writeRollPendingSelection(1, { threadId: ACTIVE_THREAD.id, issueId, title: ACTIVE_THREAD.title })
  }

  it('a failed rate keeps the pending selection', async () => {
    seedPending()
    const setErrorMessage = vi.fn()
    const rateMutate = vi.fn().mockRejectedValue(new Error('rate failed'))
    const { result } = renderUseRollRating(
      { setErrorMessage },
      { rateMutation: { mutate: rateMutate, isPending: false } },
    )

    await act(async () => { await result.current.handleSubmitRating(false) })

    expect(rateMutate).toHaveBeenCalledTimes(1)
    expect(setErrorMessage).toHaveBeenCalledWith('rate failed')
    expect(readRollPendingSelection(1)).toMatchObject({ threadId: ACTIVE_THREAD.id, issueId: 100 })
  })

  it('a successful rate of the pending issue clears the selection', async () => {
    seedPending()
    const rateMutate = vi.fn().mockResolvedValue({ rate: undefined, bootstrap: null })
    const { result } = renderUseRollRating({}, { rateMutation: { mutate: rateMutate, isPending: false } })

    await act(async () => { await result.current.handleSubmitRating(false) })

    expect(rateMutate).toHaveBeenCalledWith(expect.objectContaining({ issue_id: 100 }))
    expect(readRollPendingSelection(1)).toBeNull()
  })

  it('a successful rate of a different issue keeps the pending selection', async () => {
    // The pending issue is 999; the rating view rates issue 100 instead.
    seedPending(999)
    const rateMutate = vi.fn().mockResolvedValue({ rate: undefined, bootstrap: null })
    const { result } = renderUseRollRating({}, { rateMutation: { mutate: rateMutate, isPending: false } })

    await act(async () => { await result.current.handleSubmitRating(false) })

    expect(rateMutate).toHaveBeenCalledWith(expect.objectContaining({ issue_id: 100 }))
    expect(readRollPendingSelection(1)).toMatchObject({ issueId: 999 })
  })

  it('cancel makes no network request and the selection stays cleared after a re-render', async () => {
    seedPending()
    const rateMutate = vi.fn().mockResolvedValue({ rate: undefined, bootstrap: null })
    const refetchRollPool = vi.fn().mockResolvedValue(undefined)
    const { result, state, rerender, getController } = renderUseRollRating(
      {},
      {
        rateMutation: { mutate: rateMutate, isPending: false },
        refetchRollPool,
      },
    )
    expect(getController().selection).toMatchObject({ issueId: 100 })

    await act(async () => { await result.current.handleCancelRating() })

    // No server request and no refetch: cancel is local only.
    expect(rateMutate).not.toHaveBeenCalled()
    expect(refetchRollPool).not.toHaveBeenCalled()
    expect(state.setIsRatingView).toHaveBeenCalledWith(false)
    expect(readRollPendingSelection(1)).toBeNull()

    rerender()
    await act(async () => { await Promise.resolve() })
    expect(readRollPendingSelection(1)).toBeNull()
    expect(getController().selection).toBeNull()
  })

  it('a repeated submit activation writes once until a retryable failure releases it', async () => {
    let rejectMutate: ((error: Error) => void) | null = null
    const rateMutate = vi.fn(() => new Promise<RateMutationOutcome>((_resolve, reject) => {
      rejectMutate = reject
    }))
    const { result } = renderUseRollRating(
      {},
      { rateMutation: { mutate: rateMutate, isPending: false } },
    )

    act(() => {
      void result.current.handleSubmitRating()
      void result.current.handleSubmitRating()
    })
    expect(rateMutate).toHaveBeenCalledTimes(1)

    await act(async () => { rejectMutate?.(new Error('rate failed')) })
    // The guard releases on a retryable failure, so the next activation retries.
    act(() => { void result.current.handleSubmitRating() })
    expect(rateMutate).toHaveBeenCalledTimes(2)
  })
})

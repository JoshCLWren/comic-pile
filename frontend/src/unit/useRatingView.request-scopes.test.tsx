import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { useRatingView } from '../pages/RollPage/useRatingView'
import api from '../services/api'
import type { RollPageState, RollPageStateSetters } from '../pages/RollPage/useRollPageState'
import type { RatingThread } from '../pages/RollPage/types'
import type { ReaderContextResponse } from '../services/api-reader-context'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const READER_CONTEXT_PATH = '/api/v2/issues/100/reader-context'
const BOUNDARIES_PATH = '/api/v2/reading-boundaries'
const originalAdapter = api.defaults.adapter

let ledger: NetworkLedger
let readerContextReply: LedgerResponse
/** Thread ids each reading-boundaries batch asked for. */
let boundaryBatches: number[][]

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

const READER_CONTEXT: ReaderContextResponse = {
  issue_id: 100,
  series: {
    identity_source: 'unavailable',
    canonical_series_id: null,
    series_name: 'Saga',
    average_rating: null,
    ratings_count: 0,
    previous_issue: null,
    recent_ratings: [],
    highest_rating: null,
    lowest_rating: null,
  },
  crossovers: [],
  local_chain: { issues: [], edges: [] },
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
    openLayers: [],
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
    openLayer: vi.fn(),
    closeLayer: vi.fn(),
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

const rating = {
  updateRatingUI: vi.fn(),
  handleSubmitRating: vi.fn().mockResolvedValue(undefined),
  handleCancelRating: vi.fn().mockResolvedValue(undefined),
  handleRefreshThread: vi.fn().mockResolvedValue(undefined),
  enterRatingView: vi.fn().mockResolvedValue(undefined),
}
const snooze = { handleSnooze: vi.fn() }
const rateMutation = { isPending: false }
const snoozeMutation = { isPending: false }
const ratingViewTopRef = { current: null }

interface ScopeOverrides {
  readerContextRequested?: boolean
  readingContextRequested?: boolean
  readingBoundariesRequested?: boolean
  readingOrdersIsLoading?: boolean
  readingOrdersError?: Error | null
  connectedThreadsIsLoading?: boolean
  connectedThreadsError?: Error | null
}

function renderRatingView(initialScopes: ScopeOverrides = {}) {
  const state = mockState({ activeRatingThread: ACTIVE_THREAD })
  const params = {
    state,
    currentDie: 6,
    readerContextRequested: false,
    readingContextRequested: false,
    readingBoundariesRequested: false,
    readingOrders: [],
    connectedThreads: [],
    onShowContext: vi.fn(),
    onShowBoundaries: vi.fn(),
    readingOrdersIsLoading: false,
    readingOrdersError: null,
    connectedThreadsIsLoading: false,
    connectedThreadsError: null,
    rating,
    snooze,
    rateMutation,
    snoozeMutation,
    ratingViewTopRef,
    ...initialScopes,
  }
  const { result, rerender } = renderHook((props: typeof params) => useRatingView(props), {
    wrapper: createWrapper(),
    initialProps: params,
  })
  const setScopes = (scopes: ScopeOverrides) => rerender({ ...params, ...scopes })
  return { result, setScopes, state }
}

beforeEach(() => {
  readerContextReply = { data: READER_CONTEXT }
  boundaryBatches = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [`GET ${READER_CONTEXT_PATH}`]: () => readerContextReply,
      [`POST ${BOUNDARIES_PATH}`]: () => ({
        data: { evaluator: 'enabled', threads: { [ACTIVE_THREAD.id]: { thread_id: ACTIVE_THREAD.id, state: 'available', summary: 'Ready to read.', blockers: [] } } },
      }),
    },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = (config) => {
    if (config.method === 'post' && config.url === '/v2/reading-boundaries') {
      // SAFETY: the boundaries client always posts a { thread_ids } batch.
      boundaryBatches.push((JSON.parse(String(config.data)) as { thread_ids: number[] }).thread_ids)
    }
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

it('rating entry fetches no reader context while every optional scope is closed', async () => {
  const { result } = renderRatingView()

  expect(result.current.isReaderContextLoading).toBe(false)
  expect(result.current.readerContext).toBeNull()
  expect(result.current.readerContextError).toBeNull()

  await act(async () => { await Promise.resolve() })
  expect(sent(READER_CONTEXT_PATH)).toBe(0)
})

it('reading boundaries alone fetches canonical boundaries without reader context', async () => {
  const { result } = renderRatingView({ readingBoundariesRequested: true })
  await waitFor(() => expect(result.current.readingBoundary?.summary).toBe('Ready to read.'))
  expect(boundaryBatches).toEqual([[ACTIVE_THREAD.id]])
  expect(sent(READER_CONTEXT_PATH)).toBe(0)
})

it('opening boundaries alongside context reuses the cached reader context', async () => {
  const { result, setScopes } = renderRatingView({
    readerContextRequested: true,
    readingBoundariesRequested: true,
  })
  await waitFor(() => expect(result.current.readerContext).not.toBeNull())
  expect(sent(READER_CONTEXT_PATH)).toBe(1)

  setScopes({
    readerContextRequested: true,
    readingContextRequested: true,
    readingBoundariesRequested: true,
  })

  await act(async () => { await Promise.resolve() })
  expect(sent(READER_CONTEXT_PATH)).toBe(1)
  expect(result.current.readerContext).not.toBeNull()
})

it('exposes both optional request scopes through the rating-view boundary', () => {
  const { result } = renderRatingView({
    readingContextRequested: true,
    readingBoundariesRequested: false,
  })

  expect(result.current.readingContextRequested).toBe(true)
  expect(result.current.readingBoundariesRequested).toBe(false)
})

it('exposes bounded optional loading and error state for the cards', () => {
  const readingOrdersError = new Error('reading orders unavailable')
  const connectedThreadsError = new Error('connected threads unavailable')

  const { result } = renderRatingView({
    readingContextRequested: true,
    readingOrdersIsLoading: true,
    readingOrdersError,
    connectedThreadsIsLoading: false,
    connectedThreadsError,
  })

  expect(result.current.readingOrdersIsLoading).toBe(true)
  expect(result.current.readingOrdersError).toBe(readingOrdersError)
  expect(result.current.connectedThreadsIsLoading).toBe(false)
  expect(result.current.connectedThreadsError).toBe(connectedThreadsError)
})

it('a failed reader-context request stays out of the shared rating error channel', async () => {
  readerContextReply = { status: 503, data: { detail: 'reader context unavailable' } }
  const setErrorMessage = vi.fn()
  const state = mockState({ activeRatingThread: ACTIVE_THREAD, setErrorMessage })

  const { result } = renderHook(
    () =>
      useRatingView({
        state,
        currentDie: 6,
        readerContextRequested: true,
        readingContextRequested: true,
        readingBoundariesRequested: false,
        readingOrders: [],
        connectedThreads: [],
        onShowContext: vi.fn(),
        onShowBoundaries: vi.fn(),
        readingOrdersIsLoading: false,
        readingOrdersError: new Error('reading orders unavailable'),
        connectedThreadsIsLoading: false,
        connectedThreadsError: new Error('connected threads unavailable'),
        rating,
        snooze,
        rateMutation,
        snoozeMutation,
        ratingViewTopRef,
      }),
    { wrapper: createWrapper() },
  )

  await waitFor(() => expect(result.current.readerContextError).not.toBeNull())
  expect(result.current.readerContextError?.message).toBe('Request failed with status code 503')

  // Optional failures are available to the cards but never promoted into the
  // page-level rating errorMessage used by Save/Snooze/Skip/Cancel.
  expect(result.current.errorMessage).toBe('')
  expect(setErrorMessage).not.toHaveBeenCalled()
  expect(result.current.rateIsPending).toBe(false)
})

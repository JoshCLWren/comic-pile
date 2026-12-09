import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { clearAllRollPendingSelections, seedRollPendingSelectionFromOffer } from '../state/rollPendingSelection'
import userEvent from '@testing-library/user-event'
import { beforeEach, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import {
  useRollDieState,
  useRollEligibleIssueIds,
  useRollIssueCards,
} from '../hooks/useRollResources'
import { useBugReportRestore } from '../contexts/useBugReportRestore'
import { ToastProvider } from '../contexts/ToastProvider'
import {
  useDismissPending,
  useRoll,
  useSetDie,
} from '../hooks/useRoll'
import { useSnooze } from '../hooks/useSnooze'
import { useMoveToBack, useMoveToFront, useShuffleQueue } from '../hooks/useQueue'
import { useRate } from '../hooks'
import { useResetDice } from '../hooks/useRoll'
import { threadsApi } from '../services/api-threads'
import { createRollApi, readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import type { RollResourcesApi } from '../services/rollResourcesApi'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { createHttpClientStub } from './httpClientStub'
import { cast } from '../utils/cast'

const navigateSpy = vi.fn()

vi.mock('react-router-dom', async () => {
  const actual = await vi.importActual('react-router-dom')
  return { ...actual, useNavigate: () => navigateSpy }
})

vi.mock('../components/LazyDice3D', () => ({
  default: ({ sides }: { sides: number }) => <div data-testid="lazy-dice" data-sides={sides} />,
}))

vi.mock('../components/GlossaryLink', () => ({
  default: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}))

vi.mock('../hooks/useRollResources', () => ({
  useRollDieState: vi.fn(),
  useRollEligibleIssueIds: vi.fn(),
  useRollIssueCards: vi.fn(),
}))
vi.mock('../contexts/useBugReportRestore', () => ({ useBugReportRestore: vi.fn() }))
vi.mock('../hooks/useRoll', () => ({
  useUnsnooze: () => ({ mutate: vi.fn().mockResolvedValue({}), isPending: false }),
  useSetDie: vi.fn(),
  useResetDice: vi.fn(() => ({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false })),
  useRoll: vi.fn(),
  useDismissPending: vi.fn(),
}))
vi.mock('../hooks/useSnooze', () => ({ useSnooze: vi.fn() }))
vi.mock('../hooks/useQueue', () => ({
  useMoveToFront: vi.fn(),
  useMoveToBack: vi.fn(),
  useShuffleQueue: vi.fn(),
  useActiveSeriesCount: () => null,
  useRestoreExclusionGroup: vi.fn(),
}))
vi.mock('../hooks', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks')>()
  return { ...actual, useRate: vi.fn(), useResetDice: vi.fn() }
})
vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: { getForThread: vi.fn().mockResolvedValue({ reading_orders: [] }) },
}))
vi.mock('../services/api-threads', () => ({
  threadsApi: {
    list: vi.fn().mockResolvedValue({ threads: [], next_page_token: null }),
  },
}))
vi.mock('../services/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api')>()
  return {
    ...actual,
    threadsApi: {
      list: vi.fn().mockResolvedValue({ threads: [], next_page_token: null }),
    },
    dependenciesApi: {
      getBlockingInfo: vi.fn().mockResolvedValue({ blocking_reasons: [] }),
      getConnectedThreads: vi.fn().mockResolvedValue({ connected_threads: [] }),
    },
  }
})

// SAFETY: vi.mocked returns a typed mock whose mockReturnValue surface matches the hook; cast preserves the mock call API.
interface RollFixtureThread {
  id: number
  title: string
  issue_id?: number | null
  issue_number?: string | number | null
  cover_image_url?: string | null
  [key: string]: unknown
}

interface RollFixture {
  current_die?: number
  pending_thread_id?: number | null
  last_rolled_result?: number | null
  active_thread?: {
    id: number
    title: string
    issue_id?: number | null
    issue_number?: string | null
    last_rolled_result?: number | null
  } | null
  roll_pool?: RollFixtureThread[]
  snoozed_threads?: RollFixtureThread[]
  pool_reason?: string
  [key: string]: unknown
}

/**
 * Drive the scoped Roll resource mocks (die-state, eligible ids, cards) and
 * the browser-owned pending selection from one former bootstrap fixture.
 */
function applyRollFixture(fixture: RollFixture): void {
  const die = fixture.current_die ?? 6
  const pool = fixture.roll_pool ?? []
  mockedUseRollDieState.mockReturnValue({
    data: { die, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
  })
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: {
      die,
      issue_ids: pool.map((thread) => thread.issue_id ?? thread.id),
      thread_ids: pool.map((thread) => thread.id),
      pool_reason: fixture.pool_reason ?? 'ready',
    },
  })
  mockedUseRollIssueCards.mockReturnValue({
    data: {
      items: pool.map((thread) => ({
        issue_id: thread.issue_id ?? thread.id,
        thread_id: thread.id,
        thread_title: thread.title,
        issue_number: String(thread.issue_number ?? '1'),
        status: 'unread',
        has_confirmed_identity: false,
        mapping_state: 'unresolved',
        cover_image_url: thread.cover_image_url ?? null,
      })),
    },
  })
  writeRollSnoozes((fixture.snoozed_threads ?? []).map((thread) => thread.id))
  if (fixture.pending_thread_id) {
    const pendingThread = pool.find((thread) => thread.id === fixture.pending_thread_id)
    seedRollPendingSelectionFromOffer(null, {
      thread_id: fixture.pending_thread_id,
      title: fixture.active_thread?.title ?? pendingThread?.title,
      issue_id: fixture.active_thread?.issue_id ?? pendingThread?.issue_id ?? null,
      issue_number: fixture.active_thread?.issue_number ?? (pendingThread?.issue_number != null ? String(pendingThread.issue_number) : null),
      result: fixture.last_rolled_result ?? fixture.active_thread?.last_rolled_result ?? null,
    })
  } else {
    clearAllRollPendingSelections()
  }
}

const mockedUseRollBootstrap: {
  mockReturnValue: (value: { data: RollFixture; [key: string]: unknown }) => void
  mockClear: () => void
} = {
  mockReturnValue: (value) => {
    applyRollFixture(value.data)
  },
  mockClear: () => undefined,
}
// SAFETY: Same mock-shape widening for the scoped resource hooks; safe because the test only reads their return objects.
const mockedUseRollEligibleIssueIds = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollEligibleIssueIds))
const mockedUseRollIssueCards = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollIssueCards))
const mockedUseRollDieState = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollDieState))
// SAFETY: Same mock-shape widening for the restore hook; safe because the test only reads the mocked return object.
const mockedUseBugReportRestore = cast<ReturnType<typeof vi.fn>>(vi.mocked(useBugReportRestore))

const bootstrap = {
  session_id: 1,
  user_id: 1,
  current_die: 6,
  manual_die: null,
  pending_thread_id: null,
  last_rolled_result: null,
  active_thread: null,
  // Bootstrap faces carry their frontier issue, as the v2 adapter maps them.
  roll_pool: [
    { id: 1, title: 'Saga', issue_id: 101 },
    { id: 2, title: 'X-Men', issue_id: 201 },
  ],
  snoozed_threads: [],
  snoozed_count: 0,
}

function renderRollPage() {
  return render(
    <ToastProvider>
      <RollPage />
    </ToastProvider>
  )
}

/** The retired board/gallery is replaced by a compact candidate picker (#6045). */
function openCandidates() {
  fireEvent.click(screen.getByTestId('roll-candidates-trigger'))
}

beforeEach(() => {
  vi.clearAllMocks()
  writeRollSnoozes([])
  mockedUseRollDieState.mockReturnValue({ data: undefined })
  mockedUseRollEligibleIssueIds.mockReturnValue({ data: undefined })
  mockedUseRollIssueCards.mockReturnValue({ data: undefined })
  mockedUseRollBootstrap.mockReturnValue({
    data: bootstrap,
    refetch: vi.fn().mockResolvedValue(bootstrap),
    isPending: false,
    isError: false,
    error: null,
  })
  mockedUseBugReportRestore.mockReturnValue({
    setRestoreAction: vi.fn(),
    clearRestoreAction: vi.fn(),
    restoreLastView: vi.fn(),
  })

  // SAFETY: Test stub for useSetDie; stub shape matches the hook's mutation return and is only read for isPending/mutate.
  vi.mocked(useSetDie).mockReturnValue(cast<ReturnType<typeof useSetDie>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useRoll; minimal stub preserves the mutation contract used by the component.
  vi.mocked(useRoll).mockReturnValue(cast<ReturnType<typeof useRoll>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useDismissPending; only mutate/isPending are observed.
  vi.mocked(useDismissPending).mockReturnValue(cast<ReturnType<typeof useDismissPending>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useSnooze; stub matches the hook's mutation surface.
  vi.mocked(useSnooze).mockReturnValue(cast<ReturnType<typeof useSnooze>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useMoveToFront; minimal shape covers the exercised mutation.
  vi.mocked(useMoveToFront).mockReturnValue(cast<ReturnType<typeof useMoveToFront>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useMoveToBack; cast preserves the hook's return contract for the test.
  vi.mocked(useMoveToBack).mockReturnValue(cast<ReturnType<typeof useMoveToBack>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useShuffleQueue; stub is sufficient for the rendered harness.
  vi.mocked(useShuffleQueue).mockReturnValue(cast<ReturnType<typeof useShuffleQueue>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Test stub for useRate; cast is safe because only mutate/isPending are read.
  vi.mocked(useRate).mockReturnValue(cast<ReturnType<typeof useRate>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useResetDice).mockReturnValue(cast<ReturnType<typeof useResetDice>>({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false }))
})

it('renders the bounded bootstrap pool without Collections state', () => {
  renderRollPage()

  expect(screen.getByText('Roll')).toBeInTheDocument()
  openCandidates()
  expect(screen.getByLabelText(/2 in play, 2 mapped results/i)).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: X-Men/i })).toBeInTheDocument()
  expect(screen.queryByText(/collection/i)).not.toBeInTheDocument()
})

it('renders the scoped eligible order and passes browser snoozes to the resource (#4719)', () => {
  writeRollSnoozes([99])
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: { die: 6, issue_ids: [201], thread_ids: [2], pool_reason: 'ready' },
  })

  renderRollPage()

  // The scoped endpoint owns which bootstrap faces are in play and their
  // order. Bootstrap still supplies each face's title/metadata.
  expect(mockedUseRollEligibleIssueIds).toHaveBeenCalledWith([99])
  openCandidates()
  expect(screen.getByLabelText(/1 in play, 1 mapped result/i)).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: X-Men/i })).toBeInTheDocument()
  expect(screen.queryByRole('button', { name: /Die face \d+: Saga/i })).not.toBeInTheDocument()
})

it('drives the pool cutoff and 3D die from scoped die-state when present (#4719)', () => {
  mockedUseRollBootstrap.mockReturnValue({
    data: {
      ...bootstrap,
      current_die: 20,
      roll_pool: [
        { id: 1, title: 'Saga' },
        { id: 2, title: 'X-Men' },
        { id: 3, title: 'Runaways' },
        { id: 4, title: 'Ultimate Spider-Man' },
      ],
    },
    refetch: vi.fn().mockResolvedValue(bootstrap),
    isPending: false,
    isError: false,
    error: null,
  })
  mockedUseRollDieState.mockReturnValue({
    data: { die: 2, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
  })
  // The scoped eligible read is bounded by the same committed die (d2 now),
  // so its window is the first two fixture faces.
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: { die: 2, issue_ids: [1, 2], thread_ids: [1, 2], pool_reason: 'ready' },
  })

  renderRollPage()

  // Scoped die 2 bounds the visible pool even though the retired fixture reported d20,
  // and both rendered dice use the scoped sides.
  openCandidates()
  expect(screen.getByLabelText(/2 in play, 2 mapped results/i)).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Die face \d+: X-Men/i })).toBeInTheDocument()
  expect(screen.queryByRole('button', { name: /Die face \d+: Runaways/i })).not.toBeInTheDocument()
  const dice = screen.getAllByTestId('lazy-dice')
  expect(dice.length).toBeGreaterThan(0)
  for (const die of dice) {
    expect(die).toHaveAttribute('data-sides', '2')
  }
})

it('requests one scoped card batch and prefers its title and issue number (#4719)', () => {
  mockedUseRollBootstrap.mockReturnValue({
    data: {
      ...bootstrap,
      roll_pool: [{
        id: 1,
        title: 'Bootstrap title',
        issue_id: 11,
        issue_number: '1',
      }],
    },
    refetch: vi.fn().mockResolvedValue(bootstrap),
    isPending: false,
    isError: false,
    error: null,
  })
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: { die: 6, issue_ids: [11], thread_ids: [1], pool_reason: 'ready' },
  })
  mockedUseRollIssueCards.mockReturnValue({
    data: {
      items: [{
        issue_id: 11,
        thread_id: 1,
        thread_title: 'Canonical card title',
        issue_number: '9',
        status: 'unread',
        has_confirmed_identity: true,
        mapping_state: 'confirmed',
      }],
    },
  })

  renderRollPage()

  openCandidates()
  expect(mockedUseRollIssueCards).toHaveBeenCalledWith([11])
  expect(
    screen.getByRole('button', { name: /Die face \d+: Canonical card title, issue 9/i }),
  ).toBeInTheDocument()
  expect(
    screen.queryByRole('button', { name: /Die face \d+: Bootstrap title/i }),
  ).not.toBeInTheDocument()
})

it('prefers the scoped pool reason over bootstrap for the empty-pool copy (#4719)', () => {
  mockedUseRollBootstrap.mockReturnValue({
    data: {
      ...bootstrap,
      roll_pool: [],
      pool_reason: 'all_blocked',
    },
    refetch: vi.fn().mockResolvedValue(bootstrap),
    isPending: false,
    isError: false,
    error: null,
  })
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: { die: 6, issue_ids: [], thread_ids: [], pool_reason: 'all_completed' },
  })
  mockedUseRollIssueCards.mockReturnValue({ data: { items: [] } })

  renderRollPage()

  // An explicitly empty scoped result means zero eligible faces, not a
  // bootstrap fallback, and the scoped reason owns the empty-pool copy.
  expect(screen.getByText('Every series is completed')).toBeInTheDocument()
  expect(screen.queryByText(/waiting on earlier issues/i)).not.toBeInTheDocument()
})

it('ignores retired diagnostic reports while retaining the active pool (#4441)', () => {
  mockedUseRollBootstrap.mockReturnValue({
    data: {
      ...bootstrap,
      pool_reason: 'all_blocked',
    },
    refetch: vi.fn().mockResolvedValue(bootstrap),
    isPending: false,
    isError: false,
    error: null,
  })

  renderRollPage()

  expect(screen.queryByText('287 series waiting for earlier issues')).not.toBeInTheDocument()
  expect(screen.queryByText('23 series out of the roll pool')).not.toBeInTheDocument()
  expect(screen.queryByText('2 series waiting for earlier issues')).not.toBeInTheDocument()
  expect(screen.queryByText('1 series out of the roll pool')).not.toBeInTheDocument()
  expect(screen.getByLabelText(/2 in play, 2 mapped results/i)).toBeInTheDocument()
})

it('opens the unified exact-issue action surface from a bootstrap pool item', async () => {
  const user = userEvent.setup()
  renderRollPage()

  openCandidates()
  await user.click(screen.getByRole('button', { name: /Die face \d+: Saga/i }))

  expect(screen.getByTestId('roll-candidate-actions-modal')).toBeInTheDocument()
  expect(screen.getByText('Move to Front')).toBeInTheDocument()
  expect(screen.getByText('Move to Back')).toBeInTheDocument()
  expect(screen.getByText('Snooze')).toBeInTheDocument()
  expect(screen.getByText('Edit Series')).toBeInTheDocument()
})

it('loads every active override page only after the modal opens', async () => {
  const user = userEvent.setup()
  // SAFETY: Mocked threadsApi.list payload matches the paginated thread shape exercised by the test; the cast narrows the literal to the API response type.
  vi.mocked(threadsApi.list)
    .mockResolvedValueOnce(cast<Awaited<ReturnType<typeof threadsApi.list>>>({
      threads: [{ id: 9, title: 'First Choice', status: 'active' }],
      next_page_token: 'page-2',
    }))
    // SAFETY: Second page uses the same paginated shape; safe because only threads/next_page_token are read.
    .mockResolvedValueOnce(cast<Awaited<ReturnType<typeof threadsApi.list>>>({
      threads: [{ id: 10, title: 'Second Choice', status: 'active' }],
      next_page_token: null,
    }))

  renderRollPage()
  expect(threadsApi.list).not.toHaveBeenCalled()

  await user.click(screen.getByRole('button', { name: /pick manually/i }))

  await waitFor(() => expect(threadsApi.list).toHaveBeenCalledTimes(2))
  expect(threadsApi.list).toHaveBeenNthCalledWith(1, { page_size: 200 }, undefined)
  expect(threadsApi.list).toHaveBeenNthCalledWith(2, { page_size: 200 }, 'page-2')
  expect(await screen.findByRole('option', { name: 'First Choice' })).toBeInTheDocument()
  expect(await screen.findByRole('option', { name: 'Second Choice' })).toBeInTheDocument()
})

it('uses the scoped die in the die-selection modal when bootstrap differs (#4719)', async () => {
  const user = userEvent.setup()
  mockedUseRollBootstrap.mockReturnValue({
    data: { ...bootstrap, current_die: 8 },
    refetch: vi.fn().mockResolvedValue(bootstrap),
    isPending: false,
    isError: false,
    error: null,
  })
  mockedUseRollDieState.mockReturnValue({
    data: { die: 2, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
    isError: false,
  })

  renderRollPage()
  await user.click(screen.getByRole('button', { name: /^current die d2$/i }))
  const dieModal = screen.getByRole('dialog', { name: 'Select Die' })
  expect(within(dieModal).getByText(/die is currently d2/i)).toBeInTheDocument()
  for (const die of screen.getAllByTestId('lazy-dice')) {
    expect(die).toHaveAttribute('data-sides', '2')
  }
})

it('keeps the last committed die after a scoped refetch error, never a fabricated d6 (#6029)', async () => {
  const user = userEvent.setup()
  mockedUseRollBootstrap.mockReturnValue({
    data: { ...bootstrap, current_die: 8 },
    refetch: vi.fn().mockResolvedValue(bootstrap),
    isPending: false,
    isError: false,
    error: null,
  })
  // TanStack retains the last committed die (writes seed it) alongside
  // isError on a failed refetch. The page shows that die, not d6, and never
  // the retired bootstrap die.
  mockedUseRollDieState.mockReturnValue({
    data: { die: 2, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
    isError: true,
  })

  renderRollPage()
  await user.click(screen.getByRole('button', { name: /^current die d2$/i }))
  const dieModal = screen.getByRole('dialog', { name: 'Select Die' })
  expect(within(dieModal).getByText(/die is currently d2/i)).toBeInTheDocument()
  for (const die of screen.getAllByTestId('lazy-dice')) {
    expect(die).toHaveAttribute('data-sides', '2')
  }
})

it('names the mobile die control for the event-derived die without an Auto mode (#4353)', async () => {
  const user = userEvent.setup()
  renderRollPage()

  const dieControl = screen.getByRole('button', { name: /^current die d6$/i })
  expect(dieControl).not.toHaveTextContent('Auto')
  await user.click(dieControl)
  const dieModal = screen.getByRole('dialog', { name: 'Select Die' })
  expect(within(dieModal).queryByRole('button', { name: /^auto$/i })).not.toBeInTheDocument()
})

it('shows a retry action when scoped loading fails', async () => {
  const user = userEvent.setup()
  const scopedFailure = new Error('scoped unavailable')
  mockedUseRollDieState.mockReturnValue({
    data: undefined,
    isPending: false,
    isError: true,
    error: scopedFailure,
    failureCount: 1,
    isSuccess: false,
  })
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: undefined,
    isPending: false,
    isError: true,
    error: scopedFailure,
    failureCount: 1,
    isSuccess: false,
  })
  const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries')

  renderRollPage()
  expect(screen.getByText('Session Error')).toBeInTheDocument()

  await user.click(screen.getByRole('button', { name: 'Retry' }))
  expect(invalidateSpy).toHaveBeenCalledWith(
    expect.objectContaining({ queryKey: queryKeys.roll.dieState(), exact: true }),
  )
  invalidateSpy.mockRestore()
})

/**
 * Wire Roll's reset action to the real mutation, transport and query cache.
 * A browser-only snooze cookie and a non-d6 die are present; bootstrap still
 * reports zero snoozes. `emptyPool` seeds the scoped pool as fully hidden by
 * that cookie so the zero-choice CTA is the visible recovery path.
 */
async function setupRealResetHarness(emptyPool: boolean) {
  // The real scoped hooks share the singleton cache across this file's
  // tests; start each reset flow from a clean cache.
  queryClient.clear()
  let currentDie = 20
  const rollClient = createHttpClientStub()
  rollClient.post.mockImplementation(async (path: string) => {
    if (path === '/v2/roll/reset') {
      currentDie = 6
      return { die: 6, replayed: false }
    }
    return {}
  })
  const resetApi = createRollApi(rollClient)
  globalThis.sessionStorage?.removeItem('comicpile:roll:pending-reset')
  writeRollSnoozes([1])

  const resourcesApi: RollResourcesApi = {
    dieState: vi.fn(async () => ({
      die: currentDie,
      ladder: [2, 4, 6, 8, 10, 12, 20],
      default_die: 6,
      last_roll: null,
    })),
    eligibleIssueIds: vi.fn(async (_snoozed: readonly number[] = []) => ({
      die: currentDie,
      issue_ids: emptyPool && readRollSnoozes().length > 0 ? [] : [101],
      thread_ids: emptyPool && readRollSnoozes().length > 0 ? [] : [1],
      pool_reason: 'ready' as const,
    })),
    issueCards: vi.fn(async (ids: readonly number[]) => ({
      items: ids
        .filter((id) => id === 101)
        .map((id) => ({
          issue_id: id,
          thread_id: 1,
          thread_title: 'Saga',
          issue_number: '1',
          status: 'unread',
          has_confirmed_identity: false,
          mapping_state: 'unresolved',
          cover_image_url: null,
        })),
    })),
  }
  const realRollHooks = await vi.importActual<typeof import('../hooks/useRoll')>('../hooks/useRoll')
  const realResources = await vi.importActual<typeof import('../hooks/useRollResources')>(
    '../hooks/useRollResources',
  )
  const rollMutate = vi.fn()
  const rateMutate = vi.fn()
  const bootstrapRefetch = vi.fn().mockResolvedValue(bootstrap)
  vi.mocked(useRoll).mockReturnValue(cast<ReturnType<typeof useRoll>>({ mutate: rollMutate, isPending: false }))
  vi.mocked(useRate).mockReturnValue(cast<ReturnType<typeof useRate>>({ mutate: rateMutate, isPending: false }))
  // Seed cookie-derived scoped fixtures first, then wire the real scoped
  // hooks so the reset flow observes genuine refetches.
  mockedUseRollBootstrap.mockReturnValue({
    data: {
      ...bootstrap,
      current_die: 20,
      roll_pool: [{ id: 1, title: 'Saga', issue_id: 101 }],
      snoozed_threads: [],
      snoozed_count: 0,
    },
    refetch: bootstrapRefetch,
    isPending: false,
    isError: false,
    error: null,
  })
  // applyRollFixture derives the cookie from its (empty) snoozed summary;
  // restore this harness's browser-only snooze before wiring real hooks.
  writeRollSnoozes([1])
  vi.mocked(useResetDice).mockImplementation(() => realRollHooks.useResetDice(resetApi))
  mockedUseRollDieState.mockImplementation(() => realResources.useRollDieState(resourcesApi))
  mockedUseRollEligibleIssueIds.mockImplementation((snoozed?: readonly number[]) =>
    realResources.useRollEligibleIssueIds(snoozed, resourcesApi),
  )
  mockedUseRollIssueCards.mockImplementation((ids: readonly number[]) =>
    realResources.useRollIssueCards(ids, resourcesApi),
  )
  queryClient.setQueryData(queryKeys.roll.dieState(), {
    die: 20, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null,
  })
  if (emptyPool) {
    queryClient.setQueryData(queryKeys.roll.eligibleIssueIds([1]), {
      die: 20, issue_ids: [], thread_ids: [], pool_reason: 'ready',
    })
  }
  return { rollClient, resourcesApi, rollMutate, rateMutate, bootstrapRefetch }
}

function expectRealResetEffects(
  harness: Awaited<ReturnType<typeof setupRealResetHarness>>,
): void {
  expect(harness.rollClient.post).toHaveBeenCalledWith(
    '/v2/roll/reset',
    expect.objectContaining({ idempotency_key: expect.stringMatching(/^roll-[0-9a-f]{32}$/) }),
  )
  expect(harness.rollClient.post).toHaveBeenCalledTimes(1)
  expect(readRollSnoozes()).toEqual([])
  expect(harness.resourcesApi.eligibleIssueIds).toHaveBeenCalled()
  expect(harness.rollMutate).not.toHaveBeenCalled()
  expect(harness.rateMutate).not.toHaveBeenCalled()
  expect(harness.bootstrapRefetch).not.toHaveBeenCalled()
}

it('recovers the real reset flow from browser-only snoozes at zero choice without reading, rating or rewriting history', async () => {
  const harness = await setupRealResetHarness(true)

  renderRollPage()

  expect(mockedUseRollEligibleIssueIds).toHaveBeenCalledWith([1])
  expect(screen.getByText('Every series is snoozed')).toBeInTheDocument()
  const resetButton = screen.getByTestId('reset-dice-zero-choice')
  expect(resetButton).not.toBeDisabled()

  fireEvent.click(resetButton)

  await waitFor(() => expect(screen.getByTestId('roll-candidates-trigger')).not.toBeDisabled())
  openCandidates()
  await waitFor(() => expect(screen.getByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument())
  expect(screen.getByRole('button', { name: /current die d6/i })).toBeInTheDocument()
  expectRealResetEffects(harness)
})

it('recovers the idle Roll reset action from the die modal with the real reset mutation', async () => {
  const harness = await setupRealResetHarness(false)

  renderRollPage()
  await waitFor(() => expect(screen.getByTestId('roll-candidates-trigger')).not.toBeDisabled())
  openCandidates()
  expect(await screen.findByRole('button', { name: /Die face \d+: Saga/i })).toBeInTheDocument()
  expect(screen.queryByText('Every series is snoozed')).not.toBeInTheDocument()

  fireEvent.click(screen.getByRole('button', { name: /^current die d20$/i }))
  const dieModal = screen.getByRole('dialog', { name: 'Select Die' })
  const resetButton = within(dieModal).getByTestId('reset-dice')
  expect(resetButton).not.toBeDisabled()
  fireEvent.click(resetButton)

  await waitFor(() => expect(screen.getByRole('button', { name: /current die d6/i })).toBeInTheDocument())
  expectRealResetEffects(harness)
})

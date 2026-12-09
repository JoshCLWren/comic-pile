/**
 * #6029: the rendered Roll surfaces (header die, in-play count, board and
 * mobile gallery faces) must agree with the committed die and the committed
 * pool, using the issue's deterministic example: ordered series 1-12, series 1
 * passed by Roll Again (so it is in the browser snooze cookie).
 *
 * The server builds bootstrap `roll_pool` and the scoped eligible ids from the
 * same committed die and cookie; the page must render exactly that window,
 * including replenished faces, never a preview of the next reroll or a d6
 * fallback when a scoped read fails after a successful write.
 */
import { fireEvent, render, screen } from '@testing-library/react'
import { clearAllRollPendingSelections, seedRollPendingSelectionFromOffer } from '../state/rollPendingSelection'
import { beforeEach, describe, expect, it, vi } from 'vitest'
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
import { writeRollSnoozes } from '../services/api-roll'
import { useResponsive } from '../utils/responsive'
import { cast } from '../utils/cast'

vi.mock('react-router-dom', async () => {
  const actual = await vi.importActual('react-router-dom')
  return { ...actual, useNavigate: () => vi.fn() }
})

vi.mock('../components/LazyDice3D', () => ({
  default: ({ sides }: { sides: number }) => <div data-testid="lazy-dice" data-sides={sides} />,
}))

vi.mock('../components/GlossaryLink', () => ({
  default: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}))

vi.mock('../utils/responsive', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../utils/responsive')>()
  return { ...actual, useResponsive: vi.fn() }
})
vi.mock('../hooks/useRollResources', () => ({
  useRollDieState: vi.fn(),
  useRollEligibleIssueIds: vi.fn(),
  useRollIssueCards: vi.fn(),
}))
vi.mock('../contexts/useBugReportRestore', () => ({ useBugReportRestore: vi.fn() }))
vi.mock('../hooks/useRoll', () => ({
  useUnsnooze: () => ({ mutate: vi.fn().mockResolvedValue({}), isPending: false }),
  useSetDie: vi.fn(),
  useResetDice: () => ({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false }),
  useRoll: vi.fn(),
  useDismissPending: vi.fn(),
}))
vi.mock('../hooks/useSnooze', () => ({ useSnooze: vi.fn() }))
vi.mock('../hooks/useQueue', () => ({
  useMoveToFront: vi.fn(),
  useMoveToBack: vi.fn(),
  useShuffleQueue: vi.fn(),
  useActiveSeriesCount: () => null,
}))
vi.mock('../hooks', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks')>()
  return { ...actual, useRate: vi.fn() }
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


const LADDER = [2, 4, 6, 8, 10, 12, 20]
const SERIES = Array.from({ length: 24 }, (_, index) => ({
  id: index + 1,
  title: `Series ${index + 1}`,
  issue_id: (index + 1) * 100,
  issue_number: '1',
}))

/** The committed pool for `die` with series 1 snoozed: exclude snoozes, then take `die`. */
function committedPool(die: number) {
  return SERIES.filter((thread) => thread.id !== 1).slice(0, die)
}

function serve(die: number, eligible: { data?: unknown; isError?: boolean }) {
  const pool = committedPool(die)
  const bootstrap = {
    session_id: 1,
    user_id: 1,
    pending_thread_id: null,
    last_rolled_result: null,
    active_thread: null,
    roll_pool: pool,
    snoozed_threads: [{ id: 1, title: 'Series 1' }],
    snoozed_count: 1,
    snoozed_thread_ids: [1],
    pool_reason: 'ready',
  }
  mockedUseRollBootstrap.mockReturnValue({
    data: bootstrap,
    refetch: vi.fn().mockResolvedValue(bootstrap),
    isPending: false,
    isError: false,
    error: null,
  })
  mockedUseRollDieState.mockReturnValue({
    data: { die, ladder: LADDER, default_die: 6, last_roll: null },
    isError: false,
  })
  mockedUseRollEligibleIssueIds.mockReturnValue(eligible)
  return pool
}

function committedIds(die: number) {
  const pool = committedPool(die)
  return {
    data: {
      die,
      thread_ids: pool.map((thread) => thread.id),
      issue_ids: pool.map((thread) => thread.id * 100),
      pool_reason: 'ready',
    },
    isError: false,
  }
}

function renderedFaces(): string[] {
  // Eligible faces live in the candidate picker after the board retirement
  // (#6045); open it lazily once the committed pool has rendered.
  const trigger = screen.queryByTestId('roll-candidates-trigger')
  if (trigger != null && !trigger.hasAttribute('disabled') && !screen.queryByTestId('roll-candidates-dialog')) {
    fireEvent.click(trigger)
  }
  return screen
    .getAllByLabelText(/^Die face \d+: Series \d+/)
    .map((face) => /Series \d+/.exec(face.getAttribute('aria-label') ?? '')?.[0] ?? '')
}

function renderRollPage() {
  return render(
    <ToastProvider>
      <RollPage />
    </ToastProvider>,
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  writeRollSnoozes([])
  mockedUseRollDieState.mockReturnValue({ data: undefined })
  mockedUseRollEligibleIssueIds.mockReturnValue({ data: undefined })
  mockedUseRollIssueCards.mockReturnValue({ data: undefined })
  mockedUseBugReportRestore.mockReturnValue({
    setRestoreAction: vi.fn(),
    clearRestoreAction: vi.fn(),
    restoreLastView: vi.fn(),
  })

  // SAFETY: Test stubs for the mutation hooks; stub shapes match the mutation returns and are only read for isPending/mutate.
  vi.mocked(useSetDie).mockReturnValue(cast<ReturnType<typeof useSetDie>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useRoll).mockReturnValue(cast<ReturnType<typeof useRoll>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useDismissPending).mockReturnValue(cast<ReturnType<typeof useDismissPending>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useSnooze).mockReturnValue(cast<ReturnType<typeof useSnooze>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useMoveToFront).mockReturnValue(cast<ReturnType<typeof useMoveToFront>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useMoveToBack).mockReturnValue(cast<ReturnType<typeof useMoveToBack>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useShuffleQueue).mockReturnValue(cast<ReturnType<typeof useShuffleQueue>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useRate).mockReturnValue(cast<ReturnType<typeof useRate>>({ mutate: vi.fn(), isPending: false }))
})


describe.each([
  ['desktop board', false],
  ['mobile gallery', true],
])('committed Roll pool on the %s (#6029)', (_surface, isMobile) => {
  beforeEach(() => {
    // SAFETY: only `isMobile` is read by the Roll pool.
    vi.mocked(useResponsive).mockReturnValue(cast<ReturnType<typeof useResponsive>>({ isMobile, isTablet: false, isDesktop: !isMobile }))
    writeRollSnoozes([1])
  })

  it.each([
    // [committed die, in play]: the issue's table after Roll Again passed series 1.
    [2, 2],
    [4, 4],
    [6, 6],
    [8, 8],
    [10, 10],
    [12, 12],
    [20, 20],
  ])('d%i shows the committed window without the snoozed series (%i in play)', (die, inPlay) => {
    const pool = serve(die, committedIds(die))

    renderRollPage()

    expect(screen.getByRole('button', { name: new RegExp(`^current die d${die}$`, 'i') })).toBeInTheDocument()
    expect(screen.getByText(`${inPlay} in play`)).toBeInTheDocument()
    const faces = renderedFaces()
    expect(faces).toEqual(pool.map((thread) => thread.title))
    expect(faces).not.toContain('Series 1')
    // The next eligible rank replenishes the final face.
    expect(faces[die - 1]).toBe(`Series ${die + 1}`)
  })

  it('shows the committed die but withholds the pool when the scoped eligible read fails (#6495)', () => {
    serve(8, { data: undefined, isError: true })

    renderRollPage()

    // The scoped die-state still owns the header die, but with no eligible
    // read and no aggregate fallback the pool is honestly unavailable
    // instead of mixing a stale window (#6029).
    expect(screen.getByRole('button', { name: /^current die d8$/i })).toBeInTheDocument()
    expect(screen.getByTestId('roll-pool-unavailable')).toBeInTheDocument()
    expect(screen.queryByLabelText(/^Die face \d+: Series \d+/)).not.toBeInTheDocument()
  })
})

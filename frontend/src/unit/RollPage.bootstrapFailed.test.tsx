/**
 * Roll scoped-surface coverage with Bootstrap failed (#6495).
 *
 * The Roll page derives its empty-pool copy and its snooze shelf from scoped
 * resources only: every empty-pool branch renders from
 * `GET /v2/roll/eligible-issue-ids` while the bootstrap query is in an error
 * state, a stale bootstrap reason never leaks into the copy, and the snoozed
 * chips come from the browser snooze cookie plus the threads projection
 * instead of the bootstrap snapshot.
 */
import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { useRollEligibleIssueIds } from '../hooks/useRollResources'
import { useBugReportRestore } from '../contexts/useBugReportRestore'
import { ToastProvider } from '../contexts/ToastProvider'
import { useRoll, useSetDie } from '../hooks/useRoll'
import { useSnooze } from '../hooks/useSnooze'
import { useMoveToBack, useMoveToFront, useShuffleQueue } from '../hooks/useQueue'
import { useRate } from '../hooks'
import { writeRollSnoozes } from '../services/api-roll'
import { threadsApi } from '../services/api-threads'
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

vi.mock('../hooks/useRollBootstrap', () => ({ useRollBootstrap: vi.fn() }))
vi.mock('../hooks/useRollResources', async () => {
  const actual = await vi.importActual<typeof import('../hooks/useRollResources')>(
    '../hooks/useRollResources',
  )
  return {
    ...actual,
    useRollDieState: vi.fn(() => ({ data: undefined })),
    useRollIssueCards: vi.fn(() => ({ data: undefined })),
    useRollEligibleIssueIds: vi.fn(),
  }
})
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
  useRestoreExclusionGroup: vi.fn(),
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
    list: vi.fn(),
  },
}))

// SAFETY: vi.mocked returns a typed mock whose mockReturnValue surface matches the hook; cast preserves the mock call API.
const mockedUseRollBootstrap = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollBootstrap))
const mockedUseRollEligibleIssueIds = cast<ReturnType<typeof vi.fn>>(vi.mocked(useRollEligibleIssueIds))

/**
 * Bootstrap failed over last-known state: an empty cached pool plus an
 * unrelated stale reason. The scoped eligible read alone drives the copy.
 */
function mockBootstrapFailed() {
  const failed = {
    session_id: 1,
    user_id: 1,
    pending_thread_id: null,
    last_rolled_result: null,
    active_thread: null,
    roll_pool: [],
    snoozed_threads: [],
    snoozed_count: 0,
    pool_reason: 'all_completed',
  }
  mockedUseRollBootstrap.mockReturnValue({
    data: failed,
    refetch: vi.fn().mockResolvedValue(failed),
    isPending: false,
    isError: true,
    error: new Error('bootstrap refresh failed'),
  })
}

function renderWithPoolReason(poolReason: string) {
  mockedUseRollEligibleIssueIds.mockReturnValue({
    data: { die: 6, issue_ids: [], thread_ids: [], pool_reason: poolReason },
    isError: false,
  })
  return render(
    <ToastProvider>
      <RollPage />
    </ToastProvider>,
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  writeRollSnoozes([])
  vi.mocked(threadsApi.list).mockResolvedValue({
    threads: [],
    next_page_token: null,
  } as unknown as Awaited<ReturnType<typeof threadsApi.list>>)
  vi.mocked(useBugReportRestore).mockReturnValue(cast<ReturnType<typeof useBugReportRestore>>({
    setRestoreAction: vi.fn(),
    clearRestoreAction: vi.fn(),
    restoreLastView: vi.fn(),
  }))
  vi.mocked(useRoll).mockReturnValue(cast<ReturnType<typeof useRoll>>({ mutate: vi.fn(), isPending: false }))
  // SAFETY: Minimal stub for the die mutation; only mutate/isPending are read.
  vi.mocked(useSetDie).mockReturnValue(cast<ReturnType<typeof useSetDie>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useSnooze).mockReturnValue(cast<ReturnType<typeof useSnooze>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useMoveToFront).mockReturnValue(cast<ReturnType<typeof useMoveToFront>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useMoveToBack).mockReturnValue(cast<ReturnType<typeof useMoveToBack>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useShuffleQueue).mockReturnValue(cast<ReturnType<typeof useShuffleQueue>>({ mutate: vi.fn(), isPending: false }))
  vi.mocked(useRate).mockReturnValue(cast<ReturnType<typeof useRate>>({ mutate: vi.fn(), isPending: false }))
})

describe('Roll empty-pool reasons from scoped data with Bootstrap failed (#6495)', () => {
  it('renders the no-series branch from the scoped reason', () => {
    mockBootstrapFailed()
    renderWithPoolReason('no_series')

    expect(screen.getByText('Nothing to roll yet')).toBeInTheDocument()
    expect(screen.queryByText('Every series is completed')).not.toBeInTheDocument()
  })

  it('renders the all-blocked branch from the scoped reason', () => {
    mockBootstrapFailed()
    renderWithPoolReason('all_blocked')

    expect(screen.getByText('Series are waiting on earlier issues')).toBeInTheDocument()
    expect(screen.queryByText('Every series is completed')).not.toBeInTheDocument()
  })

  it('renders the all-completed branch from the scoped reason', () => {
    mockBootstrapFailed()
    renderWithPoolReason('all_completed')

    expect(screen.getByText('Every series is completed')).toBeInTheDocument()
  })

  it('renders the out-of-pool branch from the scoped reason', () => {
    mockBootstrapFailed()
    renderWithPoolReason('all_out_of_pool')

    expect(screen.getByText('No series are in play')).toBeInTheDocument()
    expect(screen.queryByText('Every series is completed')).not.toBeInTheDocument()
  })

  it('never falls back to a failed bootstrap pool reason', () => {
    mockBootstrapFailed()
    // A scoped response without a reason: the page renders the neutral
    // zero-choice branch, not the stale bootstrap reason.
    mockedUseRollEligibleIssueIds.mockReturnValue({
      data: { die: 6, issue_ids: [], thread_ids: [] },
      isError: false,
    })

    render(
      <ToastProvider>
        <RollPage />
      </ToastProvider>,
    )

    expect(screen.getByText('Nothing to roll yet')).toBeInTheDocument()
    expect(screen.queryByText('Every series is completed')).not.toBeInTheDocument()
  })
})

describe('Roll snooze shelf from scoped data with Bootstrap failed (#6495)', () => {
  it('renders the snoozed count and chip from the cookie plus threads projection', async () => {
    mockBootstrapFailed()
    // Bootstrap reports zero snoozes: the shelf must come from the browser
    // snooze cookie and the threads projection, never the failed snapshot.
    vi.mocked(threadsApi.list).mockResolvedValue({
      threads: [
        {
          id: 42,
          title: 'Daredevil',
          issues_remaining: 3,
          total_issues: 5,
          next_unread_issue_number: '4',
          queue_position: 1,
          status: 'active',
          is_blocked: false,
          blocking_reasons: [],
          notes: null,
          last_activity_at: null,
          comicvine_mapping: null,
          series_cover_image_url: 'https://example.test/daredevil.jpg',
          tags: [],
        },
      ],
      next_page_token: null,
      active_count: 1,
    } as unknown as Awaited<ReturnType<typeof threadsApi.list>>)
    writeRollSnoozes([42])
    mockedUseRollEligibleIssueIds.mockReturnValue({
      data: { die: 6, issue_ids: [], thread_ids: [], pool_reason: 'no_series' },
      isError: false,
    })

    render(
      <ToastProvider>
        <RollPage />
      </ToastProvider>,
    )

    // Cookie-backed emptiness: the count is scoped even with bootstrap failed.
    expect(screen.getByText('Every series is snoozed')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Snoozed \(1\)/ })).toBeInTheDocument()

    // The chip label and cover resolve from the threads projection.
    fireEvent.click(screen.getByRole('button', { name: /Snoozed \(1\)/ }))
    expect(await screen.findByText('Daredevil')).toBeInTheDocument()
    expect(screen.getByRole('img', { name: /Daredevil/i })).toHaveAttribute(
      'src',
      '/api/v2/images/proxy?url=https%3A%2F%2Fexample.test%2Fdaredevil.jpg',
    )
    expect(vi.mocked(threadsApi.list)).toHaveBeenCalledWith({ page_size: 200 }, undefined)
  })
})
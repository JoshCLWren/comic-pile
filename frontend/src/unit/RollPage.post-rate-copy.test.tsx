import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import type { IssueCard } from '../services/issueCardsApi'
import type { RateResponsePayload } from '../types'
import {
  clearRollPendingSelection,
  seedRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'

const undoSpies = vi.hoisted(() => ({
  undo: vi.fn(),
  refetchSnapshots: vi.fn(),
  showToast: vi.fn(),
}))

vi.mock('../contexts/useToast', () => ({
  useToast: () => ({ toasts: [], showToast: undoSpies.showToast, removeToast: vi.fn() }),
}))

const ratingSnapshots = {
  snapshots: [{ id: 4, description: 'After rating', created_at: '2024-05-01T10:20:00Z' }],
}

// SAFETY: the module is mocked, so the test supplies the return shape directly.
vi.mock('../hooks/useUndo', () => ({
  useUndo: () => ({ mutate: undoSpies.undo, isPending: false, isError: false }),
  useSnapshots: () => ({
    data: ratingSnapshots,
    isPending: false,
    isError: false,
    refetch: undoSpies.refetchSnapshots,
  }),
}))

const spies = vi.hoisted(() => ({
  navigate: vi.fn(),
  refetch: vi.fn().mockResolvedValue({}),
  setDie: vi.fn().mockResolvedValue({}),
  clearDie: vi.fn().mockResolvedValue({}),
  roll: vi.fn().mockResolvedValue({}),
  dismissPending: vi.fn().mockResolvedValue({}),
  snooze: vi.fn().mockResolvedValue({}),
  unsnooze: vi.fn().mockResolvedValue({}),
  moveFront: vi.fn().mockResolvedValue({}),
  moveBack: vi.fn().mockResolvedValue({}),
  shuffle: vi.fn().mockResolvedValue({}),
  rate: vi.fn(),
}))

interface HoistedHookValue {
  value: unknown
}

interface HoistedCardHookValue {
  items: IssueCard[]
}

const bootstrapHook = vi.hoisted((): HoistedHookValue => ({ value: null }))
const cardHook = vi.hoisted((): HoistedCardHookValue => ({ items: [] }))
const relatedApi = vi.hoisted(() => ({
  readingOrders: vi.fn(),
  connectedThreads: vi.fn(),
  blockingInfo: vi.fn(),
  batchBlockingInfo: vi.fn(),
}))

const bootstrapData: any = {
  session_id: 1,
  user_id: 1,
  current_die: 6,
  manual_die: null,
  session_mode: null,
  snoozed_threads: [],
  roll_pool: [{ id: 1, title: 'Saga' }],
  last_rolled_result: 4,
  pending_thread_id: 1,
  active_thread: {
    id: 1,
    title: 'Saga',
    issues_remaining: 2,
    queue_position: 1,
    total_issues: 10,
    reading_progress: '25.0%',
    issue_id: 10,
    issue_number: '4',
    next_issue_id: 11,
    next_issue_number: '5',
  },
  snoozed_count: 0,
}

const rateResponse = {
  thread_id: 1,
  issues_remaining: 1,
  queue_position: 1,
  total_issues: 10,
  reading_progress: '30.0%',
  next_unread_issue_id: 12,
  next_unread_issue_number: '6',
}

const cachedLastRead: RateResponsePayload = {
  id: 1,
  title: 'Saga',
  issues_remaining: 3,
  total_issues: 10,
  queue_position: 1,
  status: 'active',
  is_blocked: false,
  blocking_reasons: [],
  last_activity_at: '2024-05-01T10:20:00Z',
  last_rating: 2,
  notes: null,
  is_test: false,
  created_at: '2024-05-01T00:00:00Z',
  roll_reconciliation: {
    last_read: {
      issue_id: 10,
      issue_number: '4',
      read_at: '2024-05-01T10:20:00Z',
      thread_id: 1,
      thread_title: 'Saga',
    },
  },
}

vi.mock('react-router-dom', () => ({ useNavigate: () => spies.navigate }))
vi.mock('../contexts/useBugReportRestore', () => ({
  useBugReportRestore: () => ({
    setRestoreAction: vi.fn(),
    clearRestoreAction: vi.fn(),
  }),
}))
vi.mock('../hooks/useRollResources', () => ({
  useRollDieState: () => ({
    data: { die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
    isPending: false,
    isError: false,
  }),
  useRollEligibleIssueIds: () => ({
    data: { die: 6, issue_ids: [10], thread_ids: [1], pool_reason: 'ready' },
    isPending: false,
    isError: false,
  }),
  useRollIssueCards: () => ({ data: { items: cardHook.items }, isPending: false, isError: false }),
}))
vi.mock('../services/api-sessions', () => ({
  sessionApi: {
    list: vi.fn().mockResolvedValue({
      items: [{ session_id: 1, name: 'readingSessions/1' }],
      next_page_token: null,
    }),
  },
  READING_SESSION_PAGE_SIZE: 50,
}))
vi.mock('../hooks/useThread', () => ({ useStaleThreads: () => ({ data: [], refetch: spies.refetch }) }))
vi.mock('../hooks/useRoll', () => ({
  useUnsnooze: () => ({ mutate: vi.fn().mockResolvedValue({}), isPending: false }),
  useSetDie: () => ({ mutate: spies.setDie, isPending: false }),
  useResetDice: () => ({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false }),
  useRoll: () => ({ mutate: spies.roll, isPending: false }),
  useDismissPending: () => ({ mutate: spies.dismissPending, isPending: false }),
}))
vi.mock('../hooks/useSnooze', () => ({
  useSnooze: () => ({ mutate: spies.snooze, isPending: false }),
  useUnsnooze: () => ({ mutate: spies.unsnooze, isPending: false }),
}))
vi.mock('../hooks/useQueue', () => ({
  useMoveToFront: () => ({ mutate: spies.moveFront, isPending: false }),
  useMoveToBack: () => ({ mutate: spies.moveBack, isPending: false }),
  useShuffleQueue: () => ({ mutate: spies.shuffle, isPending: false }),
  useActiveSeriesCount: () => null,
  useRestoreExclusionGroup: () => ({ mutate: vi.fn(), isPending: false, isError: false }),
}))
vi.mock('../hooks', () => ({
  useRate: () => ({ mutate: spies.rate, isPending: false }),
}))
vi.mock('../hooks/useReaderContext', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks/useReaderContext')>()
  return {
    ...actual,
    useReaderContext: () => ({ context: null, isLoading: false, error: null, refetch: vi.fn() }),
  }
})
vi.mock('../services/api', () => ({
  default: {},
  threadsApi: { list: vi.fn().mockResolvedValue({ threads: [], next_page_token: null }) },
  dependenciesApi: {
    getConnectedThreads: relatedApi.connectedThreads,
    getBlockingInfo: relatedApi.blockingInfo,
    getBatchBlockingInfo: relatedApi.batchBlockingInfo,
  },
}))
vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: { getForThread: relatedApi.readingOrders },
}))
vi.mock('../components/LazyDice3D', () => ({
  default: ({ onRollComplete }: { onRollComplete?: () => void }) => (
    <div data-testid="dice">
      <button type="button" onClick={onRollComplete}>
        complete dice
      </button>
    </div>
  ),
}))
vi.mock('../components/Tooltip', () => ({
  default: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}))
vi.mock('../components/GlossaryLink', () => ({
  default: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}))

beforeEach(() => {
  vi.clearAllMocks()
  // The pending offer is browser-owned: seed the exact selection the
  // retired bootstrap fixture carried on every render.
  seedRollPendingSelectionFromOffer(null, {
    thread_id: bootstrapData.pending_thread_id,
    title: bootstrapData.active_thread.title,
    issue_id: bootstrapData.active_thread.issue_id,
    issue_number: bootstrapData.active_thread.issue_number,
    next_issue_number: bootstrapData.active_thread.next_issue_number,
    result: bootstrapData.last_rolled_result,
    issues_remaining: bootstrapData.active_thread.issues_remaining,
    queue_position: bootstrapData.active_thread.queue_position,
    total_issues: bootstrapData.active_thread.total_issues,
    reading_progress: bootstrapData.active_thread.reading_progress,
  })
  cardHook.items = [{
    issue_id: 10,
    thread_id: 1,
    thread_title: 'Saga',
    issue_number: '4',
    cover_image_url: null,
    has_confirmed_identity: true,
    mapping_state: 'confirmed',
    status: 'unread',
  }]
  undoSpies.undo.mockResolvedValue(undefined)
  undoSpies.refetchSnapshots.mockResolvedValue({ data: ratingSnapshots })
  relatedApi.readingOrders.mockResolvedValue({ reading_orders: [] })
  relatedApi.connectedThreads.mockResolvedValue({ connected_threads: [] })
  relatedApi.blockingInfo.mockResolvedValue({ blocking_reasons: [] })
  relatedApi.batchBlockingInfo.mockResolvedValue({ threads: {} })
  spies.refetch.mockResolvedValue({})
  spies.rate.mockImplementation(async () => {
    // Mirrors the real useRate reconciliation: after a successful rate the
    // pending selection for that exact issue is cleared, so the rating view
    // does not auto-open again.
    clearRollPendingSelection(null, { threadId: 1, issueId: 10 })
    return { rate: rateResponse, refreshed: true }
  })
})

describe('RollPage post-rate copy prompt', () => {
  it('shows a copy prompt after rating and copies the title + issue string', async () => {
    const user = userEvent.setup()
    const writeText = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined)

    render(<RollPage />)
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    fireEvent.change(screen.getByLabelText('Rating from 0.5 to 5.0 in steps of 0.5'), {
      target: { value: '2' },
    })

    await user.click(screen.getByTestId('save-and-continue'))

    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())
    expect(screen.getByTestId('post-rate-copy-prompt')).toHaveTextContent(
      'You just rated Saga 5 a 2/5.',
    )

    const copyButton = screen.getByRole('button', { name: 'Copy Saga 5' })
    await user.click(copyButton)

    expect(writeText).toHaveBeenCalledWith('Saga 5')
    expect(screen.getByText('Copied')).toBeInTheDocument()
  })

  it('keeps the rated comic cover on the dismissable notice after rating', async () => {
    const coverUrl = 'https://images.example.test/saga-4.jpg'
    cardHook.items = [{
      issue_id: 10,
      thread_id: 1,
      thread_title: 'Saga',
      issue_number: '4',
      cover_image_url: coverUrl,
      has_confirmed_identity: true,
      mapping_state: 'confirmed',
      status: 'read',
    }]

    render(<RollPage />)
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    await userEvent.click(screen.getByTestId('save-and-continue'))

    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())
    expect(screen.getByTestId('post-rate-cover').querySelector('img')).toHaveAttribute('src', coverUrl)
  })

  it('shows the seeded last-read strip instead of the fallback prompt', async () => {
    const user = userEvent.setup()
    queryClient.setQueryData(queryKeys.roll.lastRead(), cachedLastRead)

    render(<RollPage />)
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    await user.click(screen.getByTestId('save-and-continue'))

    await waitFor(() => expect(screen.getByTestId('last-read-strip')).toBeInTheDocument())
    expect(screen.getByTestId('last-read-strip')).toHaveTextContent('Saga 4')
    expect(screen.queryByTestId('post-rate-copy-prompt')).not.toBeInTheDocument()
  })

  it('keeps die and roll flow reachable while the prompt is visible', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())

    expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument()
    expect(screen.queryByTestId('save-and-continue')).not.toBeInTheDocument()
  })

  it('dismissing the prompt removes it without blocking the next roll', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())

    await user.click(screen.getByRole('button', { name: 'Dismiss rating saved notice' }))
    expect(screen.queryByTestId('post-rate-copy-prompt')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument()
  })

  it('reports the failure/retry state when clipboard access is denied', async () => {
    const user = userEvent.setup()
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(new Error('clipboard denied'))

    render(<RollPage />)
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())

    await user.click(screen.getByRole('button', { name: 'Copy Saga 5' }))
    expect(screen.getByText('Retry copy')).toBeInTheDocument()
    expect(screen.getByText(/Copy failed/)).toBeInTheDocument()
  })

  it('undoes the rating straight from the notice and confirms it', async () => {
    const user = userEvent.setup()

    render(<RollPage />)
    await waitFor(() => expect(screen.getByTestId('save-and-continue')).toBeInTheDocument())

    await user.click(screen.getByTestId('save-and-continue'))
    await waitFor(() => expect(screen.getByTestId('post-rate-copy-prompt')).toBeInTheDocument())
    expect(screen.getByRole('button', { name: 'Undo this rating' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Undo this rating' }))

    await waitFor(() => {
      expect(undoSpies.refetchSnapshots).toHaveBeenCalled()
      expect(undoSpies.undo).toHaveBeenCalledWith({ sessionId: 1, snapshotId: 4 })
    })
    expect(undoSpies.showToast).toHaveBeenCalledWith(
      'Rating for "Saga 5" has been undone',
      'success',
    )
    await waitFor(() =>
      expect(screen.queryByTestId('post-rate-copy-prompt')).not.toBeInTheDocument(),
    )
  })
})
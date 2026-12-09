import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { threadsApi } from '../services/api-threads'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { writeRollSnoozes, clearAllRollPendingSelections } from '../services/api-roll'
import {
  clearAllRollPendingSelections,
  readRollPendingSelection,
  seedRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'
import type {
  BootstrapData,
  HoistedMockValue,
  ParentDieStateOverride,
  ParentEligibleOverride,
  ParentRollHookValue,
  RollFixture,
  SessionData,
  StaleTestThread,
} from './rollFixtureMocks'
import { spies } from '../unit/rollFixtureMocks'

vi.mock('../contexts/useToast', () => ({ useToast: () => ({ toasts: [], showToast: vi.fn(), removeToast: vi.fn() }) }))

const sessionHook = vi.hoisted((): HoistedMockValue => ({ value: null }))
const bootstrapHook = vi.hoisted((): HoistedMockValue => ({ value: null }))
const eligibleHook = vi.hoisted((): HoistedMockValue => ({ value: null }))
const dieStateHook = vi.hoisted((): HoistedMockValue => ({ value: null }))
const relatedApi = vi.hoisted(() => ({ readingOrders: vi.fn(), connectedThreads: vi.fn(), blockingInfo: vi.fn(), batchBlockingInfo: vi.fn() }))
const sessionData: SessionData = { current_die: 6, snoozed_threads: [] }
const bootstrapData: BootstrapData = { current_die: 6, snoozed_threads: [], roll_pool: [{ id: 1, title: 'Saga' }], snoozed_count: 0, manual_die: null, last_rolled_result: null, pending_thread_id: null, active_thread: null, snoozed_count: 0 }
let staleData: StaleTestThread[] = []
let threadsValue: typeof threadData | undefined = threadData

vi.mock('react-router-dom', () => ({ useNavigate: () => spies.navigate }))

vi.mock('../contexts/useBugReportRestore', () => ({
  useBugReportRestore: () => ({
    setRestoreAction: vi.fn((restore: () => void) => restore()),
    clearRestoreAction: vi.fn(),
  }),
}))

vi.mock('../hooks/useSession', () => ({ useSession: () => sessionHook.value ?? ({ data: sessionData, refetch: spies.refetch }) }))

vi.mock('../hooks/useRollResources', async () => {
  const { createParentRollResourceMocks } = await import('./rollFixtureMocks')
  const bootstrapHookValue = () => {
    // SAFETY: the hoisted slot is written only with ParentRollHookValue shapes in this suite.
    return bootstrapHook.value as HoistedMockValue | null
  }
  const dieStateOverride = () => {
    // SAFETY: the slot is written only with the scoped die-state return shape in this suite.
    return dieStateHook.value as ParentDieStateOverride | null
  }
  const eligibleOverride = () => {
    // SAFETY: the slot is written only with the scoped eligible-ids return shape in this suite.
    return eligibleHook.value as ParentEligibleOverride | null
  }
  return createParentRollResourceMocks({
    getFixture: () => bootstrapHook.value?.data ?? bootstrapData,
    getHookValue: bootstrapHook.value,
    getDieOverride: dieStateOverride,
    getEligibleOverride: eligibleOverride,
  })
})

vi.mock('../hooks/useIssueCards', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks/useIssueCards')>()
  return {
    ...actual,
    useIssueCards: spies.fetchRatingCard,
  }
})

vi.mock('../hooks/useThread', () => ({ useStaleThreads: () => ({ data: staleData, refetch: spies.refetch }) }))

vi.mock('../hooks/useRoll', () => ({
  useUnsnooze: () => ({ mutate: spies.unsnoozeNative, isPending: false }),
  useSetDie: () => ({ mutate: spies.setDie, isPending: false }),
  useResetDice: () => ({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false }),
  useRoll: () => ({ mutate: spies.roll, isPending: false }),
  useDismissPending: () => ({ mutate: spies.dismissPending, isPending: false }),
}))

vi.mock('../hooks/useSnooze', () => ({ useSnooze: () => ({ mutate: spies.snooze, isPending: false }), useUnsnooze: () => ({ mutate: spies.unsnooze, isPending: false }) }))

vi.mock('../hooks/useQueue', () => ({
  useMoveToFront: () => ({ mutate: spies.moveFront, isPending: false }),
  useMoveToBack: () => ({ mutate: spies.moveBack, isPending: false }),
  useShuffleQueue: () => ({ mutate: spies.shuffle, isPending: false }),
  useActiveSeriesCount: () => null,
  useRestoreExclusionGroup: () => ({ mutate: vi.fn(), isPending: false, isError: false }),
}))

vi.mock('../hooks', () => ({
  useRate: () => ({ mutate: spies.rate, isPending: false }),
  useReaderContext: async (importOriginal) => {
    const actual = await importOriginal<typeof import('../hooks/useReaderContext')>()
    return {
      ...actual,
      useReaderContext: () => ({ context: null, isLoading: false, error: null, refetch: vi.fn() }),
    }
  },
}))

vi.mock('../services/api-threads', () => ({
  threadsApi: { list: vi.fn().mockResolvedValue({ threads: [{ id: 1, title: 'Saga', status: 'active' }], next_page_token: null }) },
}))

vi.mock('../services/api-sessions', () => ({
  READING_SESSION_PAGE_SIZE: 50,
  sessionApi: { list: vi.fn().mockResolvedValue({ items: [{ session_id: 1, name: 'readingSessions/1' }], next_page_token: null }) },
}))

vi.mock('../services/api', () => ({ default: {} }))

vi.mock('../services/api-dependencies', () => ({ dependenciesApi: { getConnectedThreads: relatedApi.connectedThreads, getBlockingInfo: relatedApi.blockingInfo, getBatchBlockingInfo: relatedApi.batchBlockingInfo } }))

vi.mock('../components/LazyDice3D', () => ({
  default: ({ onRollComplete }: { onRollComplete?: () => void }) => (
    <div data-testid="dice"><button type="button" onClick={onRollComplete}>complete dice</button></div>
  ),
}))

vi.mock('../components/Tooltip', () => ({ default: ({ children }: { children: React.ReactNode }) => <>{children}</> }))

vi.mock('../components/GlossaryLink', () => ({ default: ({ children }: { children: React.ReactNode }) => <>{children}</> }))

vi.mock('../components/Modal', () => ({
  default: ({ isOpen, title, children, onClose, 'data-testid': testId }: {
    isOpen: boolean;
    title: string;
    children: React.ReactNode;
    onClose: () => void;
    'data-testid'?: string;
  }) => isOpen ? (
    <section data-testid={testId}>
      <h2>{title}</h2>
      <button onClick={onClose}>close modal</button>
      {children}
    </section>
  ) : null,
}))

vi.mock('../components/CollectionDialog', () => ({
  default: ({ collection }: { collection: { name?: string } | null }) => (
    <div data-testid="collection-dialog">collection dialog {collection?.name ?? 'new'}</div>
  ),
}))

vi.mock('../components/MigrationDialog', () => ({
  default: ({ onComplete, onSkip, onClose }: {
    onComplete: (thread: unknown) => void;
    onSkip: () => void;
    onClose: () => void;
  }) => (
    <div>
      <button onClick={onSkip}>skip migration</button>
      <button onClick={onClose}>close migration</button>
      <button onClick={() => onComplete({ id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1, total_issues: 10 })}>complete migration</button>
    </div>
  ),
}))

vi.mock('../components/SimpleMigrationDialog', () => ({
  default: ({ onComplete, onClose }: { onComplete: (issue: string) => void; onClose: () => void }) => (
    <div>
      <button onClick={() => onComplete('1')}>complete simple</button>
      <button onClick={onClose}>close simple</button>
    </div>
  ),
}))

interface ThreadPoolMockProps {
  onThreadClick: (thread: unknown) => void
  onShuffle: () => void
  onUnsnooze: () => void
  onToggleSnoozed: () => void
  presentation?: { dieSlot?: React.ReactNode }
}

vi.mock('../pages/RollPage/components/ThreadPool', () => ({
  ThreadPool: (props: ThreadPoolMockProps) => (
    <div>
      {props.presentation?.dieSlot}
      <button onClick={() => props.onThreadClick({ id: 1, title: 'Saga' })}>thread</button>
      <button onClick={props.onShuffle}>shuffle pool</button>
      <button onClick={props.onUnsnooze}>unsnooze</button>
      <button onClick={props.onToggleSnoozed}>toggle snoozed</button>
    </div>
  ),
}))

interface RatingViewMockData {
  activeRatingThread: { title?: string; issue_number?: string | null } | null
  errorMessage: string
  onUpdateRating: (value: string) => void
  onSubmitRating: (finishSession: boolean) => void
  onSnooze: () => void
  onCancel: () => void
  onRefreshThread: () => void
}

vi.mock('../pages/RollPage/components/RatingView', () => ({
  RatingView: (props: { data?: RatingViewMockData; coverUrl?: string | null }) => {
    const data = props.data
    const thread = data?.activeRatingThread ?? null
    // SAFETY: RatingView now receives one colocated data object (see useRatingView); the mock reads thread metadata and handler callbacks from data so firing them here triggers the real RollPage handlers with their declared argument shapes.
    return <div>
      <span data-testid="rating-thread-metadata">{thread?.title ?? 'missing'}:{thread?.issue_number ?? 'none'}</span>
      {props.coverUrl && <img alt="Rating cover" src={props.coverUrl} />}
      {data?.errorMessage ? <span>{data.errorMessage}</span> : null}
      <button onClick={() => { data?.onUpdateRating('5') }}>update rating</button>
      <button onClick={() => { data?.onUpdateRating('4') }}>threshold rating</button>
      <button onClick={() => { data?.onUpdateRating('1') }}>update low rating</button>
      <button onClick={() => { data?.onSubmitRating(false) }}>save rating</button>
      <button onClick={() => { data?.onSubmitRating(true) }}>finish rating</button>
      <button onClick={() => { data?.onSnooze() }}>snooze rating</button>
      <button onClick={() => { data?.onCancel() }}>cancel rating</button>
      <button onClick={() => { data?.onRefreshThread() }}>refresh rating</button>
    </div>
  },
}))

describe('RollPage parent handlers', () => {
  afterEach(() => vi.useRealTimers())

  beforeEach(() => {
    vi.clearAllMocks()
    clearAllRollPendingSelections()
    writeRollSnoozes([])
    sessionHook.value = null
    bootstrapHook.value = null
    dieStateHook.value = null
    eligibleHook.value = null
    spies.fetchRatingCard.mockReturnValue({ data: undefined })
    relatedApi.readingOrders.mockResolvedValue({ reading_orders: [] })
    relatedApi.connectedThreads.mockResolvedValue({ connected_threads: [] })
    relatedApi.blockingInfo.mockResolvedValue({ blocking_reasons: ['Read the prerequisite first'] })
    relatedApi.batchBlockingInfo.mockResolvedValue({
      threads: { 2: { blocking_dependencies: [{ thread_id: 9, thread_title: 'Prequel', issue_number: '1', label: 'Read the prerequisite first' }] } },
    })
    staleData = []
    threadsValue = threadData
    sessionData.current_die = 6
    sessionData.snoozed_threads = []
    sessionData.manual_die = undefined
    sessionData.last_rolled_result = undefined
    threadData.splice(1)
    bootstrapData.current_die = sessionData.current_die
    bootstrapData.manual_die = sessionData.manual_die ?? null
    bootstrapData.pending_thread_id = null
    bootstrapData.last_rolled_result = sessionData.last_rolled_result ?? null
    bootstrapData.active_thread = null
    bootstrapData.roll_pool = (threadsValue
      ? threadsValue.flatMap((t) => t.status === 'active' && !t.is_blocked ? [{ id: t.id, title: t.title }] : [])
      : threadData.flatMap((t) => t.status === 'active' && !t.is_blocked ? [{ id: t.id, title: t.title }] : [])
    )
    bootstrapData.snoozed_threads = sessionData.snoozed_threads
    bootstrapData.snoozed_count = 0
    bootstrapData.pool_reason = 'ready'
    for (const mutation of [
      spies.setDie,
      spies.roll,
      spies.dismissPending,
      spies.snooze,
      spies.unsnooze,
      spies.moveFront,
      spies.moveBack,
      spies.shuffle,
    ]) {
      mutation.mockResolvedValue({ thread_id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1, total_issues: 10, result: 3 })
    }
    // Rate publishes its authoritative bootstrap snapshot to the page; the mock
    // mirrors that contract so no page-level bootstrap refetch is expected.
    spies.rate.mockImplementation(async () => {
      clearAllRollPendingSelections()
      return {
        rate: { thread_id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1, total_issues: 10, result: 3 },
        refreshed: true,
      }
    })
  })

  it('executes pool actions, roll recovery, and modal callbacks', async () => {
    render(<RollPage />)
    await fireEvent.click(screen.getByRole('button', { name: 'thread' }))
    expect(screen.getByRole('heading', { name: 'Saga' })).toBeInTheDocument()
    fireEvent.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    expect(screen.getByTestId('manual-rating-workspace')).toContainElement(screen.getByTestId('direct-read-issue-panel'))
    fireEvent.click(screen.getByRole('button', { name: 'Cancel reading' }))
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'update rating' }))
    fireEvent.click(screen.getByRole('button', { name: 'refresh rating' }))
    fireEvent.click(screen.getByRole('button', { name: 'save rating' }))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'save rating' })).not.toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: /^Pick manually$/ }))
    fireEvent.click(screen.getByRole('button', { name: 'close modal' }))
    fireEvent.click(screen.getByRole('button', { name: 'shuffle pool' }))
    fireEvent.click(screen.getByRole('button', { name: 'toggle snoozed' }))
    fireEvent.click(screen.getByTestId('confirm-shuffle-queue'))
    await waitFor(() => expect(spies.shuffle).toHaveBeenCalled())
  })

  it('offers the existing migration dialog for a counter-only manual Roll selection', async () => {
    render(<RollPage />)
    fireEvent.click(screen.getByRole('button', { name: 'thread' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    expect(screen.getByTestId('direct-read-issue-panel')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Set up issue tracking' }))
    expect(screen.queryByTestId('direct-read-issue-panel')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'skip migration' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'skip migration' }))
    expect(screen.getByTestId('direct-read-issue-panel')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'save rating' })).not.toBeInTheDocument()
  })

  it('returns to the direct issue card after successfully setting up tracking', async () => {
    render(<RollPage />)
    fireEvent.click(screen.getByRole('button', { name: 'thread' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    fireEvent.click(screen.getByRole('button', { name: 'Set up issue tracking' }))
    expect(screen.getByRole('button', { name: 'complete migration' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'complete migration' }))
    await waitFor(() => expect(screen.getByTestId('direct-read-issue-panel')).toBeInTheDocument())
    expect(screen.queryByRole('button', { name: 'save rating' })).not.toBeInTheDocument()
  })

  it 'closes manual issue tracking without starting an automatic Roll rating', async () => {
    render(<RollPage />)
    fireEvent.click(screen.getByRole('button', { name: 'thread' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    fireEvent.click(screen.getByRole('button', { name: 'Set up issue tracking' }))
    fireEvent.click(screen.getByRole('button', { name: 'close migration' }))
    await waitFor(() => expect(screen.getByTestId('direct-read-issue-panel')).toBeInTheDocument())
    expect(screen.queryByRole('button', { name: 'save rating' })).not.toBeInTheDocument()
  })

  it('allows a visible snoozed manual pick when the whole-series list fails', async () => {
    const user = userEvent.setup()
    bootstrapData.snoozed_threads = [
      { id: 99, title: 'Snoozed Saga' },
    ]
    bootstrapData.snoozed_count = 1
    // SAFETY: only the list fields the manual picker reads are exercised here.
    vi.mocked(threadsApi.list)
      .mockRejectedValueOnce(new Error('series list offline'))
      .mockResolvedValue({
        threads: [{ id: 1, title: 'Saga', status: 'active' }, { id: 99, title: 'Snoozed Saga', status: 'active' }],
        next_page_token: null,
      } as never)
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: /^Pick manually$/ }))
    const picker = screen.getAllByRole('combobox').at(-1)!
    await user.click(picker)
    await user.click(await screen.findByRole('option', { name: /Snoozed Saga/ }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    expect(screen.getByTestId('roll-candidate-actions-modal')).toHaveTextContent('Snoozed Saga')
  })

  it('gates the whole-queue shuffle behind a cancelable confirmation (#3261)', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'shuffle pool' }))
    // One click opens the confirmation and must not reorder the queue.
    const dialog = await screen.findByTestId('shuffle-queue-dialog')
    expect(within(dialog).getByRole('heading', { name: 'Shuffle Queue' })).toBeInTheDocument()
    expect(within(dialog).getByText(/cannot be undone/i)).toBeInTheDocument()
    expect(spies.shuffle).not.toHaveBeenCalled()
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByTestId('shuffle-queue-dialog')).not.toBeInTheDocument())
    expect(spies.shuffle).not.toHaveBeenCalled()
    await user.click(screen.getByRole('button', { name: 'shuffle pool' }))
    await user.click(await screen.findByTestId('confirm-shuffle-queue'))
    await waitFor(() => expect(spies.shuffle).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(screen.queryByTestId('shuffle-queue-dialog')).not.toBeInTheDocument())
  })

  it('refreshes an active rating thread with complete and partial metadata', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'refresh rating' })).toBeInTheDocument())
    spies.refetch.mockResolvedValue({ active_thread: {
      id: 1,
      issues_remaining: null,
      queue_position: null,
      total_issues: null,
      reading_progress: null,
      issue_id: null,
      issue_number: null,
      next_issue_id: null,
      next_issue_number: null,
      last_rolled_result: null,
    } })
    await user.click(screen.getByRole('button', { name: 'refresh rating' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
  })

  it('executes the remaining selected-thread actions and die controls', async () => {
    render(<RollPage />)
    const user = userEvent.setup()
    const openActions = async () => user.click(screen.getByRole('button', { name: 'thread' }))
    await openActions()
    await user.click(screen.getByRole('button', { name: /move to front/i }))
    await openActions()
    await user.click(screen.getByRole('button', { name: /move to back/i }))
    await openActions()
    const snoozeAction = screen.getAllByRole('button', { name: /snooze/i })
      .find((button) => button.textContent?.includes('Snooze') && !button.textContent?.includes('toggle'))
    if (!snoozeAction) throw new Error('Snooze action not found')
    await user.click(snoozeAction)
    await openActions()
    await user.click(screen.getByRole('button', { name: /edit series/i }))
    expect(spies.navigate).toHaveBeenCalledWith('/thread/1', { state: { openEditModal: true } })
    await user.click(screen.getAllByRole('button', { name: 'd6' })[0]!)
    await user.click(screen.getAllByRole('button', { name: 'd4' })[0]!)
    expect(screen.queryByRole('button', { name: 'Auto' })).not.toBeInTheDocument()
    expect(spies.setDie).toHaveBeenCalled()
  })

  it('runs the dice keyboard and timed roll completion paths', async () => {
    vi.useFakeTimers()
    render(<RollPage />)
    const die = screen.getByRole('button', { name: 'Roll the dice' })
    fireEvent.keyDown(die, { key: 'Enter' })
    fireEvent.keyDown(die, { key: 'Tab' })
    await act(async () => { await vi.advanceTimersByTimeAsync(1200) })
    expect(spies.roll).toHaveBeenCalled()
    fireEvent.keyDown(die, { key: ' ' })
    vi.useRealTimers()
  })

  it('cleans up an in-flight roll and renders manual-die state', async () => {
    vi.useFakeTimers()
    sessionData.manual_die = 4
    sessionData.last_rolled_result = 3
    const { unmount } = render(<RollPage />)
    const die = screen.getByRole('button', { name: 'Roll the dice' })
    fireEvent.click(die)
    await act(async () => { await vi.advanceTimersByTimeAsync(800) })
    unmount()
    vi.useRealTimers()
    sessionData.manual_die = undefined
    sessionData.last_rolled_result = undefined
  })

  it('manual picker opens an issue card without overriding Roll and a pending Roll still rates normally', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: /^Pick manually$/ }))
    const picker = screen.getAllByRole('combobox').at(-1)!
    await user.click(picker)
    await user.click(screen.getByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    expect(screen.getByTestId('roll-candidate-actions-modal')).toHaveTextContent('Saga')
    await user.click(screen.getByRole('button', { name: 'close modal' }))
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'cancel rating' }))
  })

  it('returns from an unrelated manual pick to the existing pending rating without a Roll mutation', async () => {
    const user = userEvent.setup()
    bootstrapData.pending_thread_id = 2
    bootstrapData.last_rolled_result = 4
    bootstrapData.active_thread = { id: 2, title: 'Pending Comic', issues_remaining: 2, queue_position: 1, total_issues: 8, issue_id: 21, issue_number: '4', next_issue_id: 22 }
    render(<RollPage />)
    await waitFor(() => expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Pending Comic:4'))
    await user.click(screen.getByRole('button', { name: /^Pick manually$/ }))
    const picker = screen.getAllByRole('combobox').at(-1)!
    await user.click(picker)
    await user.click(screen.getByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await user.click(await screen.findByRole('button', { name: 'Read in the reader' }))
    expect(screen.getByTestId('manual-rating-workspace')).toHaveTextContent('Saga')
    await user.click(screen.getByRole('button', { name: 'Cancel reading' }))
    expect(screen.queryByTestId('manual-rating-workspace')).not.toBeInTheDocument()
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Pending Comic:4')
    expect(spies.roll).not.toHaveBeenCalled()
    expect(spies.rate).not.toHaveBeenCalled()
    expect(spies.dismissPending).not.toHaveBeenCalled()
    expect(spies.setDie).not.toHaveBeenCalled()
    expect(spies.snooze).not.toHaveBeenCalled()
  }

  it 'leaves for the queue from the header chrome without dropping the pending read', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await user.click(screen.getByTestId('roll-back-to-queue'))
    expect(spies.dismissPending).not.toHaveBeenCalled()
    await waitFor(() => expect(spies.invalidateRollBootstrapOnNavigation).toHaveBeenCalled())
    await waitFor(() => expect(spies.navigate).toHaveBeenCalledWith('/queue'))
    // "Back to queue" is navigation, not resolution (issue #3761): the pending
    // read must survive, so the header action never dismisses it. It marks
    // the bootstrap cache stale instead of eagerly refetching, which avoids
    // an extra HTTP request on navigation while preserving the no-stale-pending
    // guarantee (issue #4140). The reader still lands on /queue (issue #3107).
    expect(spies.dismissPending).not.toHaveBeenCalled()
    await waitFor(() => expect(spies.navigate).toHaveBeenCalledWith('/queue'))
    // "Back to queue" is navigation, not resolution (issue #3761): the pending
    // read must survive, so the header action never dismisses it. It marks
    // the bootstrap cache stale instead of eagerly refetching, which avoids
    // an extra HTTP request on navigation while preserving the no-stale-pending
    // guarantee (issue #4140). The reader still lands on /queue (issue #3107).
    expect(screen.getByTestId('roll-back-to-queue')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument()
  }

  it('resumes the same pending read when the reader returns to Roll from the queue', async () => {
    const user = userEvent.setup()
    const { unmount } = render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await user.click(screen.getByTestId('roll-back-to-queue'))
    expect(spies.dismissPending).not.toHaveBeenCalled()
    await waitFor(() => expect(spies.navigate).toHaveBeenCalledWith('/queue'))
    // Returning to Roll remounts the page and hydrates from bootstrap. Because
    // "Back to queue" never dismissed the read, the server still reports the
    // same pending thread and the rating view comes back for that series
    // (issue #3761) instead of falling through to the empty die view.
    bootstrapData.pending_thread_id = 1
    bootstrapData.active_thread = {
      id: 1,
      title: 'Saga',
      issues_remaining: 2,
      queue_position: 1,
      total_issues: 10,
      last_rolled_result: 3,
    }
    unmount()
    render(<RollPage />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Saga')
  }

  it('keeps the rating workspace out of a generic full-workspace panel', async () => {
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByTestId('roll-header-workspace')).toBeInTheDocument())
    const workspace = screen.getByTestId('roll-workspace')
    expect(workspace.className).toContain('surface-panel')
    expect(workspace.className).not.toContain('rounded-xl')
  }

  it('reports action, shuffle, and rating failures without losing the page', async () => {
    const user = userEvent.setup()
    const error = new Error('operation failed')
    spies.shuffle.mockRejectedValue(error)
    spies.moveFront.mockRejectedValue(error)
    spies.moveBack.mockRejectedValue(error)
    spies.snooze.mockRejectedValue(error)
    spies.rate.mockRejectedValue(error)
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'shuffle pool' }))
    await user.click(await screen.findByTestId('confirm-shuffle-queue'))
    await waitFor(() => expect(screen.getByTestId('shuffle-queue-error')).toHaveTextContent('Failed to shuffle pool: operation failed'))
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /move to front/i }))
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /move to back/i }))
    await user.click(screen.getByRole('button', { name: 'thread' }))
    const snooze = screen.getAllByRole('button', { name: /snooze/i })
      .find((button) => button.textContent?.includes('Snooze') && !button.textContent?.includes('toggle'))
    if (!snooze) throw new Error('Snooze action not found')
    await user.click(snooze)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'save rating' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    expect(errorSpy).toHaveBeenCalled()
    errorSpy.mockRestore()
  })

  it('handles pending rating cancellation and refresh failure without using legacy manual overrides', async () => {
    const user = userEvent.setup()
    const error = new Error('failed')
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'cancel rating' })).toBeInTheDocument())
    spies.refetch.mockRejectedValueOnce(error)
    await user.click(screen.getByRole('button', { name: 'refresh rating' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'cancel rating' })).toBeInTheDocument())
    spies.refetch.mockResolvedValue({})
    // Cancel is a local clear of the browser-owned selection (#6493): no
    // dismiss request and no server refresh.
    await user.click(screen.getByRole('button', { name: 'cancel rating' }))
    expect(spies.dismissPending).not.toHaveBeenCalled()
    await waitFor(() => expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /^Pick manually$/ }))
    const picker = screen.getAllByRole('combobox').at(-1)!
    await user.click(picker)
    await user.click(screen.getByRole('option', { name: 'Saga' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    expect(screen.getByTestId('roll-candidate-actions-modal')).toBeInTheDocument()
  })

  it('handles normal roll failures and unresolved pending conflicts', async () => {
    vi.useFakeTimers()
    const error = Object.assign(new Error('roll failed'), { response: { status: 500, data: { detail: 'server down' } } })
    spies.roll.mockRejectedValue(error)
    render(<RollPage />)
    fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
    await act(async () => { await vi.advanceTimersByTimeAsync(1300) })
    expect(spies.roll).toHaveBeenCalled()
    vi.useRealTimers()
    cleanup()
    vi.useFakeTimers()
    spies.roll.mockRejectedValue(Object.assign(new Error('pending'), { response: { status: 409, data: { detail: 'pending already exists' } } }))
    bootstrapData.pending_thread_id = 1
    bootstrapData.last_rolled_result = 4
    bootstrapData.active_thread = { id: 1, title: 'Recovered', issues_remaining: 1, queue_position: 1, total_issues: 4 }
    render(<RollPage />)
    fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
    await act(async () => { await vi.advanceTimersByTimeAsync(1300) })
    await act(async () => { await Promise.resolve(); await Promise.resolve() })
    expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument()
    vi.useRealTimers()
    cleanup()
  }

  it('keeps a completed rating when the authoritative snapshot is unavailable', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'finish rating' })).toBeInTheDocument())
    spies.rate.mockResolvedValueOnce({ rate: { thread_id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1, total_issues: 10, result: 3 }, bootstrap: null })
    await user.click(screen.getByRole('button', { name: 'finish rating' }))
  }
]
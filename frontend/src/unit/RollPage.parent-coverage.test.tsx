import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import RollPage from '../pages/RollPage'
import { threadsApi } from '../services/api-threads'
vi.mock('../contexts/useToast', () => ({ useToast: () => ({ toasts: [], showToast: vi.fn(), removeToast: vi.fn() }) }))

const spies = vi.hoisted(() => ({
  navigate: vi.fn(),
  refetch: vi.fn().mockResolvedValue({}),
  invalidateRollBootstrapOnNavigation: vi.fn().mockResolvedValue({}),
  setDie: vi.fn().mockResolvedValue({}),
  roll: vi.fn().mockResolvedValue({}), dismissPending: vi.fn().mockResolvedValue({}),
  snooze: vi.fn().mockResolvedValue({}),
  unsnooze: vi.fn().mockResolvedValue({}), unsnoozeNative: vi.fn().mockResolvedValue({}), moveFront: vi.fn().mockResolvedValue({}),
  moveBack: vi.fn().mockResolvedValue({}), shuffle: vi.fn().mockResolvedValue({}),
  rate: vi.fn().mockResolvedValue({}),
  setPending: vi.fn().mockResolvedValue({ thread_id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 10, issue_id: 11, issue_number: '2', next_issue_id: 12, next_issue_number: '3', result: 3 }),
  getIssue: vi.fn(),
  listIssues: vi.fn(),
  patchIssue: vi.fn(),
}))

const exactIssue = {
  id: 11,
  thread_id: 1,
  issue_number: '2',
  status: 'unread',
  position: 2,
  created_at: '2026-11-28T00:00:00Z',
  read_at: null,
}

interface HoistedMockValue {
  value: unknown
}

interface SessionData {
  current_die: number
  snoozed_threads: Array<{ id: number; title: string; format: string }>
  manual_die?: number
  last_rolled_result?: number | null
}

interface BootstrapData {
  current_die: number
  snoozed_threads: Array<{ id: number; title: string; format: string }>
  roll_pool: Array<{ id: number; title: string; format: string; issue_id?: number | null; issue_number?: string | null }>
  manual_die?: number | null
  last_rolled_result?: number | null
  pending_thread_id?: number | null
  active_thread?: unknown
  snoozed_count: number
  pool_reason?: 'ready' | 'no_series' | 'all_blocked' | 'all_completed' | 'all_out_of_pool'
}

const sessionHook = vi.hoisted((): HoistedMockValue => ({ value: null }))
const bootstrapHook = vi.hoisted((): HoistedMockValue => ({ value: null }))
const dieStateHook = vi.hoisted((): HoistedMockValue => ({ value: null }))
const relatedApi = vi.hoisted(() => ({ readingOrders: vi.fn(), connectedThreads: vi.fn(), blockingInfo: vi.fn(), batchBlockingInfo: vi.fn() }))
const sessionData: SessionData = { current_die: 6, snoozed_threads: [] }
const bootstrapData: BootstrapData = { current_die: 6, snoozed_threads: [], roll_pool: [{ id: 1, title: 'Saga', format: 'Comic' }], manual_die: null, last_rolled_result: null, pending_thread_id: null, active_thread: null, snoozed_count: 0 }
const threadData: Array<{ id: number; title: string; format: string; status: string; is_blocked?: boolean }> = [{ id: 1, title: 'Saga', format: 'Comic', status: 'active' }]
interface StaleTestThread {
  id: number
  title: string
  format: string
  status: string
  is_blocked?: boolean
  last_activity_at?: string
  created_at?: string
}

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
vi.mock('../hooks/useRollBootstrap', () => ({ useRollBootstrap: () => bootstrapHook.value ?? ({ data: bootstrapData, refetch: spies.refetch, isPending: false, isError: false, error: null }) }))
vi.mock('../hooks/useRollResources', () => ({
  useRollDieState: () => dieStateHook.value ?? ({ data: undefined, isError: false }),
  useRollEligibleIssueIds: () => ({ data: undefined }),
  useRollIssueCards: () => ({ data: undefined }),
}))
vi.mock('../hooks/useThread', () => ({ useStaleThreads: () => ({ data: staleData, refetch: spies.refetch }) }))
vi.mock('../hooks/useRoll', () => ({
  useUnsnooze: () => ({ mutate: spies.unsnoozeNative, isPending: false }),
  useSetDie: () => ({ mutate: spies.setDie, isPending: false }),
  useResetDice: () => ({ mutate: vi.fn().mockResolvedValue({ die: 6, replayed: false }), isPending: false }),
  useRoll: () => ({ mutate: spies.roll, isPending: false }), useDismissPending: () => ({ mutate: spies.dismissPending, isPending: false }),
}))
vi.mock('../hooks/useSnooze', () => ({ useSnooze: () => ({ mutate: spies.snooze, isPending: false }), useUnsnooze: () => ({ mutate: spies.unsnooze, isPending: false }) }))
vi.mock('../hooks/useQueue', () => ({ useMoveToFront: () => ({ mutate: spies.moveFront, isPending: false }), useMoveToBack: () => ({ mutate: spies.moveBack, isPending: false }), useShuffleQueue: () => ({ mutate: spies.shuffle, isPending: false }), useActiveSeriesCount: () => null, useRestoreExclusionGroup: () => ({ mutate: vi.fn(), isPending: false, isError: false }) }))
vi.mock('../hooks', () => ({ useRate: () => ({ mutate: spies.rate, isPending: false }) }))
vi.mock('../services/api-taste', () => ({
  tasteApi: {
    getDiscoveries: vi.fn().mockResolvedValue({ discoveries: [], generated_at: new Date().toISOString() }),
    dismiss: vi.fn().mockResolvedValue({ dismissed: true }),
    submitVerdict: vi.fn().mockResolvedValue({}),
  },
}))
vi.mock('../hooks/useReaderContext', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks/useReaderContext')>()
  return {
    ...actual,
    useReaderContext: () => ({ context: null, isLoading: false, error: null, refetch: vi.fn() }),
  }
})
vi.mock('../services/api-threads', () => ({ threadsApi: { setPending: spies.setPending, list: vi.fn().mockResolvedValue({ threads: [{ id: 1, title: 'Saga', format: 'Comic', status: 'active' }], next_page_token: null }) } }))
vi.mock('../services/api-sessions', () => ({ sessionApi: {} }))
vi.mock('../services/api', () => ({ default: {} }))
vi.mock('../services/api-issues', () => ({
  issuesApi: {
    get: (issueId: number) => spies.getIssue(issueId),
    list: (threadId: number, params: unknown) => spies.listIssues(threadId, params),
  },
}))
vi.mock('../services/issueCardsApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/issueCardsApi')>()
  return {
    ...actual,
    issueCardsApi: {
      ...actual.issueCardsApi,
      fetchCards: vi.fn().mockResolvedValue([]),
      patchIssue: (issueId: number, payload: unknown) => spies.patchIssue(issueId, payload),
    },
  }
})
vi.mock('../services/api-dependencies', () => ({ dependenciesApi: { getConnectedThreads: relatedApi.connectedThreads, getBlockingInfo: relatedApi.blockingInfo, getBatchBlockingInfo: relatedApi.batchBlockingInfo } }))
vi.mock('../services/api-reading-orders', () => ({ readingOrdersApi: { getForThread: relatedApi.readingOrders } }))
vi.mock('../query/cacheEffects', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../query/cacheEffects')>()
  return {
    ...actual,
    invalidateRollBootstrapOnNavigation: spies.invalidateRollBootstrapOnNavigation,
  }
})
vi.mock('../components/LazyDice3D', () => ({
  default: ({ onRollComplete }: { onRollComplete?: () => void }) => (
    <div data-testid="dice"><button type="button" onClick={onRollComplete}>complete dice</button></div>
  ),
}))
vi.mock('../components/Tooltip', () => ({ default: ({ children }: { children: React.ReactNode }) => <>{children}</> }))
vi.mock('../components/GlossaryLink', () => ({ default: ({ children }: { children: React.ReactNode }) => <>{children}</> }))
// SAFETY: the mock only forwards `data-testid` so tests can scope to a specific dialog; the real Modal owns portal/focus behavior these tests do not exercise.
vi.mock('../components/Modal', () => ({ default: ({ isOpen, title, children, onClose, 'data-testid': testId }: { isOpen: boolean; title: string; children: React.ReactNode; onClose: () => void; 'data-testid'?: string }) => isOpen ? <section data-testid={testId}><h2>{title}</h2><button onClick={onClose}>close modal</button>{children}</section> : null }))
vi.mock('../components/CollectionDialog', () => ({ default: ({ collection }: { collection: { name?: string } | null }) => <div data-testid="collection-dialog">collection dialog {collection?.name ?? 'new'}</div> }))
vi.mock('../components/MigrationDialog', () => ({ default: ({ onComplete, onSkip, onClose }: { onComplete: (thread: unknown) => void; onSkip: () => void; onClose: () => void }) => <div><button onClick={onSkip}>skip migration</button><button onClick={onClose}>close migration</button><button onClick={() => onComplete({ id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 10, next_unread_issue_id: 11, next_unread_issue_number: '2' })}>complete migration</button></div> }))
vi.mock('../components/SimpleMigrationDialog', () => ({ default: ({ onComplete, onClose }: { onComplete: (issue: string) => void; onClose: () => void }) => <div><button onClick={() => onComplete('1')}>complete simple</button><button onClick={onClose}>close simple</button></div> }))
interface ThreadPoolMockProps {
  onThreadClick: (thread: unknown) => void
  onShuffle: () => void
  onUnsnooze: () => void
  onToggleSnoozed: () => void
  presentation?: { dieSlot?: React.ReactNode }
}
vi.mock('../pages/RollPage/components/ThreadPool', () => ({ ThreadPool: (props: ThreadPoolMockProps) => <div>{props.presentation?.dieSlot}<button onClick={() => props.onThreadClick({ id: 1, title: 'Saga', format: 'Comic', issue_id: bootstrapData.roll_pool[0]?.issue_id ?? null, issue_number: bootstrapData.roll_pool[0]?.issue_number ?? null })}>thread</button><button onClick={props.onShuffle}>shuffle pool</button><button onClick={props.onUnsnooze}>unsnooze</button><button onClick={props.onToggleSnoozed}>toggle snoozed</button></div> }))
interface RatingViewMockData {
  activeRatingThread: { title?: string; issue_number?: string | null } | null
  errorMessage: string
  onUpdateRating: (value: string) => void
  onSubmitRating: (finishSession: boolean) => void
  onSnooze: () => void
  onCancel: () => void
  onRefreshThread: () => void
}
vi.mock('../pages/RollPage/components/RatingView', () => ({ RatingView: (props: { data?: RatingViewMockData }) => {
  const data = props.data
  const thread = data?.activeRatingThread ?? null
  // SAFETY: RatingView now receives one colocated data object (see useRatingView); the mock reads thread metadata and handler callbacks from data so firing them here triggers the real RollPage handlers with their declared argument shapes.
  return <div>
    <span data-testid="rating-thread-metadata">{thread?.title ?? 'missing'}:{thread?.issue_number ?? 'none'}</span>
    {data?.errorMessage ? <span>{data.errorMessage}</span> : null}
    <button onClick={() => { data?.onUpdateRating('5') }}>update rating</button><button onClick={() => { data?.onUpdateRating('4') }}>threshold rating</button><button onClick={() => { data?.onUpdateRating('1') }}>update low rating</button><button onClick={() => { data?.onSubmitRating(false) }}>save rating</button><button onClick={() => { data?.onSubmitRating(true) }}>finish rating</button><button onClick={() => { data?.onSnooze() }}>snooze rating</button><button onClick={() => { data?.onCancel() }}>cancel rating</button><button onClick={() => { data?.onRefreshThread() }}>refresh rating</button>
  </div>
} }))

/**
 * A rating workspace is reachable from a real pending random Roll offer,
 * not from an intentional manual Read Now action (#5525).
 */
function enterPendingRollRating() {
  bootstrapData.pending_thread_id = 1
  bootstrapData.active_thread ??= {
    id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2,
    queue_position: 1, total_issues: 10, issue_id: 11,
    issue_number: '2', next_issue_id: 12, next_issue_number: '3',
    result: 3,
  }
  fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
}

describe('RollPage parent handlers', () => {
  afterEach(() => vi.useRealTimers())

  beforeEach(() => {
    vi.clearAllMocks()
    sessionHook.value = null
    bootstrapHook.value = null
    dieStateHook.value = null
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
    bootstrapData.roll_pool = (threadsValue ? threadsValue.flatMap((t) => t.status === 'active' && !t.is_blocked ? [{ id: t.id, title: t.title, format: t.format }] : []) : threadData.flatMap((t) => t.status === 'active' && !t.is_blocked ? [{ id: t.id, title: t.title, format: t.format }] : []))
    bootstrapData.snoozed_threads = sessionData.snoozed_threads
    bootstrapData.snoozed_count = 0
    bootstrapData.pool_reason = 'ready'
    for (const mutation of [spies.setDie, spies.roll, spies.dismissPending, spies.snooze, spies.unsnooze, spies.moveFront, spies.moveBack, spies.shuffle]) mutation.mockResolvedValue({ thread_id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 10, result: 3 })
    // Rate publishes its authoritative bootstrap snapshot to the page; the mock
    // mirrors that contract so no page-level bootstrap refetch is expected.
    spies.rate.mockImplementation(async () => ({
      rate: { thread_id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 10, result: 3 },
      bootstrap: { ...bootstrapData },
    }))
    spies.setPending.mockResolvedValue({ thread_id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 10, issue_id: 11, issue_number: '2', next_issue_id: 12, next_issue_number: '3', result: 3 })
    spies.getIssue.mockImplementation(async (issueId: number) => ({ ...exactIssue, id: issueId }))
    spies.listIssues.mockImplementation(async (threadId: number) => ({
      issues: [{ ...exactIssue, thread_id: threadId }],
      next_page_token: null,
    }))
    spies.patchIssue.mockResolvedValue({
      issue: { ...exactIssue, status: 'read', rating: 4 },
      thread: {
        id: 1, issues_remaining: 1, status: 'active',
        next_unread_issue_id: 12, last_rating: 4, reading_progress: 0.5,
      },
    })
  })

  it('executes pool actions, roll recovery, and modal callbacks', async () => {
    render(<RollPage />)
    await fireEvent.click(screen.getByRole('button', { name: 'thread' }))
    expect(screen.getByRole('heading', { name: 'Saga' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Saga:2')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(spies.setPending).not.toHaveBeenCalled()
    expect(spies.rate).not.toHaveBeenCalled()
    await userEvent.setup().click(screen.getByRole('button', { name: 'cancel rating' }))
    expect(screen.queryByTestId('manual-rating-stage')).not.toBeInTheDocument()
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

  function counterOnlyFixture() {
    bootstrapData.active_thread = {
      id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2,
      queue_position: 1, total_issues: 10, issue_id: null, issue_number: null,
    }
    spies.listIssues.mockResolvedValueOnce({ issues: [], next_page_token: null })
  }

  it('offers the existing migration dialog for a counter-only manual Roll selection', async () => {
    counterOnlyFixture()
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'skip migration' })).toBeInTheDocument())
    expect(screen.queryByTestId('manual-rating-stage')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'skip migration' }))
    expect(screen.getByTestId('manual-read-error')).toHaveTextContent(/no individually tracked unread issue/i)
    expect(screen.queryByRole('button', { name: 'save rating' })).not.toBeInTheDocument()
    expect(spies.setPending).not.toHaveBeenCalled()
  })

  it('enters the page-level workspace after counter-only tracking setup succeeds', async () => {
    counterOnlyFixture()
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'complete migration' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'complete migration' }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Saga:2')
    expect(spies.setPending).not.toHaveBeenCalled()
  })

  it('closes tracking setup with an explicit error and no automatic Roll rating', async () => {
    counterOnlyFixture()
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'close migration' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'close migration' }))
    expect(screen.getByTestId('manual-read-error')).toHaveTextContent(/issue tracking is required/i)
    expect(screen.queryByTestId('manual-rating-stage')).not.toBeInTheDocument()
    expect(spies.setPending).not.toHaveBeenCalled()
  })

  it('allows a visible snoozed manual pick when the whole-series list fails', async () => {
    const user = userEvent.setup()
    bootstrapData.snoozed_threads = [
      { id: 99, title: 'Snoozed Saga', format: 'Comic' },
    ]
    bootstrapData.snoozed_count = 1
    vi.mocked(threadsApi.list).mockRejectedValueOnce(new Error('series list offline'))
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: /^Pick manually$/ }))
    const picker = screen.getAllByRole('combobox').at(-1)!
    await user.click(picker)
    await user.click(await screen.findByRole('option', { name: /Snoozed Saga/ }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Snoozed Saga')
    expect(spies.setPending).not.toHaveBeenCalled()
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
      id: 1, issues_remaining: null, queue_position: null, total_issues: null,
      reading_progress: null, issue_id: null, issue_number: null,
      next_issue_id: null, next_issue_number: null, last_rolled_result: null,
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
    await user.click(screen.getByRole('option', { name: 'Saga (Comic)' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Saga')
    expect(spies.setPending).not.toHaveBeenCalled()
    await user.click(screen.getByRole('button', { name: 'cancel rating' }))
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'cancel rating' }))
  })

  it('leaves for the queue from the header chrome without dropping the pending read', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())

    await user.click(screen.getByTestId('roll-back-to-queue'))

    // "Back to queue" is navigation, not resolution (issue #3761): the pending
    // read must survive, so the header action never dismisses it. It marks
    // the bootstrap cache stale instead of eagerly refetching, which avoids
    // an extra HTTP request on navigation while preserving the no-stale-pending
    // guarantee (issue #4140). The reader still lands on /queue (issue #3107).
    expect(spies.dismissPending).not.toHaveBeenCalled()
    await waitFor(() => expect(spies.invalidateRollBootstrapOnNavigation).toHaveBeenCalled())
    await waitFor(() => expect(spies.navigate).toHaveBeenCalledWith('/queue'))

    // navigate is mocked here, so the page is still mounted. The preserved
    // pending read keeps the rating controls available rather than leaving the
    // header with an action that silently drops the selection.
    expect(screen.getByTestId('roll-back-to-queue')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument()
  })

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
      format: 'Comic',
      issues_remaining: 2,
      queue_position: 1,
      total_issues: 10,
      last_rolled_result: 3,
    }
    unmount()
    render(<RollPage />)

    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Saga')
  })

  it('keeps the rating workspace out of a generic full-workspace panel', async () => {
    render(<RollPage />)

    // The die view keeps its ordinary panel chrome.
    expect(screen.getByTestId('roll-workspace').className).toContain('surface-panel')

    enterPendingRollRating()
    await waitFor(() => expect(screen.getByTestId('roll-header-workspace')).toBeInTheDocument())

    // Rating mode is page-level composition: a generic rounded/glass parent
    // around the whole workspace would make the page read as one giant card.
    const workspace = screen.getByTestId('roll-workspace')
    expect(workspace.className).not.toContain('surface-panel')
    expect(workspace.className).not.toContain('rounded-xl')
  })

  it('reports action, shuffle, and rating failures without losing the page', async () => {
    const user = userEvent.setup()
    const error = new Error('operation failed')
    spies.shuffle.mockRejectedValue(error)
    spies.moveFront.mockRejectedValue(error)
    spies.moveBack.mockRejectedValue(error)
    spies.snooze.mockRejectedValue(error)
    spies.rate.mockRejectedValue(error)
    spies.setPending.mockRejectedValue(error)
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    render(<RollPage />)

    await user.click(screen.getByRole('button', { name: 'shuffle pool' }))
    await user.click(await screen.findByTestId('confirm-shuffle-queue'))
    // A failed shuffle keeps the confirmation open and the reason renders
    // inside it rather than in a blocking native alert (issue #4193).
    await waitFor(() =>
      expect(screen.getByTestId('shuffle-queue-error')).toHaveTextContent(
        'Failed to shuffle pool: operation failed',
      ),
    )
    await user.click(within(screen.getByTestId('shuffle-queue-dialog')).getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByTestId('shuffle-queue-error')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /move to front/i }))
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /move to back/i }))
    await user.click(screen.getByRole('button', { name: 'thread' }))
    const snooze = screen.getAllByRole('button', { name: /snooze/i })
      .find((button) => button.textContent?.includes('Snooze') && !button.textContent?.includes('toggle'))
    if (!snooze) throw new Error('Snooze action not found')
    await user.click(snooze)

    spies.setPending.mockResolvedValue({ thread_id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 10, issue_id: 11, issue_number: '2', next_issue_id: 12, next_issue_number: '3', result: 3 })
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
    // The native dismiss removes the pending offer before bootstrap refresh.
    // Keep this mock faithful so pending-session hydration cannot reopen it.
    spies.dismissPending.mockImplementationOnce(async () => {
      bootstrapData.pending_thread_id = null
      bootstrapData.active_thread = null
    })
    await user.click(screen.getByRole('button', { name: 'cancel rating' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: /^Pick manually$/ }))
    const picker = screen.getAllByRole('combobox').at(-1)!
    await user.click(picker)
    await user.click(screen.getByRole('option', { name: 'Saga (Comic)' }))
    await user.click(screen.getByRole('button', { name: 'Open issue card' }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    expect(spies.setPending).not.toHaveBeenCalled()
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
    spies.refetch.mockResolvedValue({ pending_thread_id: null })
    render(<RollPage />)
    fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
    await act(async () => { await vi.advanceTimersByTimeAsync(1300) })
    expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument()
    vi.useRealTimers()

    cleanup()
    vi.useFakeTimers()
    spies.roll.mockRejectedValue(Object.assign(new Error('pending'), { response: { status: 409, data: { detail: 'pending already exists' } } }))
    spies.refetch.mockResolvedValue({ pending_thread_id: 1, last_rolled_result: 4, active_thread: { id: 1, title: 'Recovered', format: 'Comic', issues_remaining: 1, queue_position: 1, total_issues: 4 } })
    render(<RollPage />)
    fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
    await act(async () => { await vi.advanceTimersByTimeAsync(1300) })
    await act(async () => { await Promise.resolve(); await Promise.resolve() })
    expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument()
    vi.useRealTimers()
  })

  it('renders snoozed and mobile die states without diagnostic reports', async () => {
    sessionData.snoozed_threads = Array.from({ length: 6 }, (_, index) => ({ id: index + 9, title: `Snoozed ${index}`, format: 'Comic' }))
    bootstrapData.snoozed_threads = sessionData.snoozed_threads
    bootstrapData.snoozed_count = 6
    render(<RollPage />)
    expect(screen.getByText('offset active')).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: /^current die d6$/i }))
    expect(screen.getByRole('heading', { name: 'Select Die' })).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: 'close modal' }))
    expect(screen.getByRole('button', { name: 'toggle snoozed' })).toBeInTheDocument()
    expect(screen.queryByText(/out of the roll pool/i)).not.toBeInTheDocument()
    sessionData.snoozed_threads = []
  })

  it('shows the maximum-die snooze guidance', () => {
    sessionData.current_die = 20
    bootstrapData.current_die = 20
    dieStateHook.value = {
      // Selected die is scoped-only (#4352): drive d20 from die-state.
      data: { die: 20, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
      isError: false,
    }
    sessionData.snoozed_threads = [{ id: 9, title: 'Snoozed', format: 'Comic' }]
    bootstrapData.snoozed_threads = [{ id: 9, title: 'Snoozed', format: 'Comic' }]
    bootstrapData.snoozed_count = 1
    render(<RollPage />)
    expect(screen.getByText(/pool at max size/)).toBeInTheDocument()
  })

  it('falls back to the standard die display for an unsupported session die', () => {
    sessionData.current_die = 7
    render(<RollPage />)
    expect(screen.getAllByRole('button', { name: 'd6' })[0]).toBeInTheDocument()
  })

  it('separates snoozed threads from the active pool', () => {
    sessionData.snoozed_threads = [{ id: 1, title: 'Saga', format: 'Comic' }]
    bootstrapData.snoozed_threads = [{ id: 1, title: 'Saga', format: 'Comic' }]
    bootstrapData.snoozed_count = 1
    bootstrapData.roll_pool = [{ id: 1, title: 'Saga', format: 'Comic' }]
    render(<RollPage />)
    expect(screen.getByRole('button', { name: 'toggle snoozed' })).toBeInTheDocument()
    expect(screen.queryByText(/waiting for earlier issues/i)).not.toBeInTheDocument()
    sessionData.snoozed_threads = []
  })

  it('covers low ratings, finish-session ratings, unsnooze, and snooze failure', async () => {
    const user = userEvent.setup()
    render(<RollPage />)

    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'update low rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'update low rating' }))
    // A successful server snooze retires the pending offer in the refreshed
    // bootstrap. The previous inert mock incorrectly kept it pending forever.
    spies.snooze.mockImplementationOnce(async () => {
      bootstrapData.pending_thread_id = null
      bootstrapData.active_thread = null
      return { refreshed: true }
    })
    await user.click(screen.getByRole('button', { name: 'snooze rating' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument())

    spies.snooze.mockRejectedValueOnce(new Error('snooze failed'))
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'snooze rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'snooze rating' }))
    await waitFor(() => expect(screen.getByText('snooze failed')).toBeInTheDocument())
  })

  it('covers dice-ladder boundary prediction and selected-thread unsnooze action', async () => {
    const user = userEvent.setup()
    sessionData.current_die = 4
    bootstrapData.current_die = 4
    sessionData.snoozed_threads = [{ id: 1, title: 'Saga', format: 'Comic' }]
    bootstrapData.snoozed_threads = [{ id: 1, title: 'Saga', format: 'Comic' }]
    bootstrapData.snoozed_count = 1
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    const action = screen.getAllByRole('button', { name: /unsnooze/i })
      .find((button) => button.textContent?.includes('Unsnooze') && !button.textContent?.includes('toggle'))
    if (!action) throw new Error('Selected-thread unsnooze action not found')
    await user.click(action)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'update low rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'update low rating' }))
    await user.click(screen.getByRole('button', { name: 'update rating' }))
    cleanup()
    sessionData.current_die = 20
    bootstrapData.current_die = 20
    sessionData.snoozed_threads = []
    bootstrapData.snoozed_threads = []
    bootstrapData.snoozed_count = 0
    // The first pending offer belongs to the previous unmounted component.
    // The second render starts with an idle Roll die, as a fresh server state.
    bootstrapData.pending_thread_id = null
    bootstrapData.active_thread = null
    render(<RollPage />)
    await user.click(screen.getAllByRole('button', { name: 'd20' })[0]!)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'update low rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'update low rating' }))
  })

  it('unsnoozes through the native v2 mutation, never the retired v1 mutation', async () => {
    render(<RollPage />)

    await userEvent.setup().click(screen.getByRole('button', { name: 'unsnooze' }))
    // The native v2 unsnooze (#4589) is called once; the retired v1 server
    // mutation must never be called and the page must stay interactive.
    await waitFor(() => expect(spies.unsnoozeNative).toHaveBeenCalledTimes(1))
    expect(spies.unsnooze).not.toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'unsnooze' })).toBeInTheDocument()
  })

  it('does not expose retired stale or blocked candidates as Roll actions', () => {
    staleData = [
      { id: 8, title: 'Blocked old', format: 'Comic', status: 'active', is_blocked: true, created_at: '2000-01-01' },
      { id: 9, title: 'Recent', format: 'Comic', status: 'active', is_blocked: false, last_activity_at: new Date().toISOString(), created_at: '2000-01-01' },
    ]
    render(<RollPage />)
    expect(screen.queryByRole('button', { name: 'read stale' })).not.toBeInTheDocument()
    expect(screen.queryByText(/series you haven't opened recently/i)).not.toBeInTheDocument()
    expect(spies.setPending).not.toHaveBeenCalled()
  })

  it('renders safely while the thread list is unavailable', () => {
    threadsValue = undefined
    render(<RollPage />)
    expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument()
  })

  it('manual Read Now enters the page workspace without a legacy offer or roll rate', async () => {
    render(<RollPage />)
    await userEvent.setup().click(screen.getByRole('button', { name: 'thread' }))
    await userEvent.setup().click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Saga:2')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(spies.setPending).not.toHaveBeenCalled()
    expect(spies.rate).not.toHaveBeenCalled()
    expect(spies.dismissPending).not.toHaveBeenCalled()
    expect(spies.roll).not.toHaveBeenCalled()
  })

  it('shows a visible loading state while the exact manual issue resolves', async () => {
    let resolveIssue: ((issue: typeof exactIssue) => void) | null = null
    spies.getIssue.mockImplementationOnce(() => new Promise((resolve) => {
      resolveIssue = resolve
    }))
    bootstrapData.roll_pool = [{ id: 1, title: 'Saga', format: 'Comic', issue_id: 11, issue_number: '2' }]
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /Read Now/ }))
    expect(await screen.findByTestId('manual-read-loading')).toBeInTheDocument()
    expect(screen.queryByTestId('manual-rating-stage')).not.toBeInTheDocument()
    await act(async () => {
      resolveIssue?.({ ...exactIssue })
      await Promise.resolve()
    })
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    expect(screen.queryByTestId('manual-read-loading')).not.toBeInTheDocument()
  })

  it('saves manual Read Now once through the direct command and leaves an unrelated offer intact', async () => {
    bootstrapData.pending_thread_id = 1
    bootstrapData.active_thread = {
      id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2,
      queue_position: 1, total_issues: 10, issue_id: 11, issue_number: '2',
      next_issue_id: 12, next_issue_number: '3', last_rolled_result: 4,
    }
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    expect(spies.dismissPending).not.toHaveBeenCalled()
    await user.click(screen.getByRole('button', { name: 'update rating' }))
    await user.click(screen.getByRole('button', { name: 'save rating' }))
    await waitFor(() => expect(screen.queryByTestId('manual-rating-stage')).not.toBeInTheDocument())
    expect(spies.patchIssue).toHaveBeenCalledTimes(1)
    expect(spies.patchIssue).toHaveBeenCalledWith(11, expect.objectContaining({ status: 'read', rating: 5 }))
    expect(spies.rate).not.toHaveBeenCalled()
    expect(spies.dismissPending).not.toHaveBeenCalled()
    expect(spies.roll).not.toHaveBeenCalled()
    expect(bootstrapData.pending_thread_id).toBe(1)
  })

  it('cannot duplicate a manual read when Save is pressed twice in one tick', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'save rating' }))
    fireEvent.click(screen.getByRole('button', { name: 'save rating' }))
    await waitFor(() => expect(spies.patchIssue).toHaveBeenCalledTimes(1))
  })

  it('keeps a recoverable manual workspace after a failed direct save', async () => {
    spies.patchIssue.mockRejectedValueOnce(new Error('direct save failed'))
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'save rating' }))
    await waitFor(() => expect(screen.getByText('direct save failed')).toBeInTheDocument())
    expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'save rating' }))
    await waitFor(() => expect(spies.patchIssue).toHaveBeenCalledTimes(2))
    errorSpy.mockRestore()
  })

  it('opens an unmapped non-frontier exact issue manually without a mapping prerequisite', async () => {
    bootstrapData.roll_pool = [{ id: 1, title: 'Saga', format: 'Comic', issue_id: 11, issue_number: '2' }]
    spies.getIssue.mockResolvedValueOnce({ ...exactIssue, issue_number: '7' })
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    expect(spies.getIssue).toHaveBeenCalledWith(11)
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Saga:7')
    await user.click(screen.getByRole('button', { name: 'cancel rating' }))
    expect(spies.patchIssue).not.toHaveBeenCalled()
  })

  it('cancels manual Read Now without dismissing an unrelated pending offer', async () => {
    bootstrapData.pending_thread_id = 1
    bootstrapData.active_thread = {
      id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2,
      queue_position: 1, total_issues: 10, issue_id: 11, issue_number: '2',
      next_issue_id: 12, next_issue_number: '3', last_rolled_result: 4,
    }
    const user = userEvent.setup()
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'cancel rating' }))
    expect(screen.queryByTestId('manual-rating-stage')).not.toBeInTheDocument()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(spies.dismissPending).not.toHaveBeenCalled()
    expect(spies.patchIssue).not.toHaveBeenCalled()
    expect(spies.rate).not.toHaveBeenCalled()
    expect(bootstrapData.pending_thread_id).toBe(1)
  })

  it('hydrates a pending id from the queue when session metadata belongs elsewhere', async () => {
    sessionHook.value = {
      data: {
        current_die: 6,
        pending_thread_id: 1,
        last_rolled_result: null,
        active_thread: { id: 2, title: 'Other', format: 'Comic', issues_remaining: 1, queue_position: 2, total_issues: 2, issue_id: 21, next_issue_id: 22 },
        snoozed_threads: [],
      },
      refetch: spies.refetch,
    }
    bootstrapData.pending_thread_id = 1
    bootstrapData.last_rolled_result = null
    bootstrapData.active_thread = { id: 2, title: 'Other', format: 'Comic', issues_remaining: 1, queue_position: 2, total_issues: 2, last_rolled_result: null, issue_id: 21, next_issue_id: 22 }
    bootstrapData.roll_pool = [{ id: 1, title: 'Saga', format: 'Comic' }]
    render(<RollPage />)
    await waitFor(() => expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Saga'))
  })

  it('never loads hidden blocking reasons for retired exclusion sections', async () => {
    threadData.push({ id: 2, title: 'Blocked', format: 'Comic', status: 'active', is_blocked: true })
    relatedApi.batchBlockingInfo.mockReset().mockResolvedValue({
      threads: { 2: { blocking_dependencies: [{ thread_id: 9, thread_title: 'Prequel', issue_number: '1', label: 'Read the prerequisite first' }] } },
    })
    render(<RollPage />)

    expect(relatedApi.batchBlockingInfo).not.toHaveBeenCalled()
    expect(screen.queryByText(/Read the prerequisite first/)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'read stale' })).not.toBeInTheDocument()
    expect(screen.queryByText(/series waiting for earlier issues/i)).not.toBeInTheDocument()
    threadData.splice(1)
  })

  it('uses the safe die fallback when a pending session has an invalid die', async () => {
    sessionHook.value = {
      data: {
        current_die: 0,
        pending_thread_id: 1,
        last_rolled_result: null,
        active_thread: { id: 1, title: 'Pending Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 8 },
        snoozed_threads: [],
      },
      refetch: spies.refetch,
    }
    bootstrapData.current_die = 0
    bootstrapData.pending_thread_id = 1
    bootstrapData.last_rolled_result = null
    bootstrapData.active_thread = { id: 1, title: 'Pending Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 8, last_rolled_result: null, issue_id: 11, next_issue_id: 12 }
    render(<RollPage />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
  })

  it('handles set-die failures from the controls', async () => {
    spies.setDie.mockRejectedValue(new Error('die failed'))
    render(<RollPage />)
    await userEvent.setup().click(screen.getAllByRole('button', { name: 'd6' })[0]!)
    await userEvent.setup().click(screen.getAllByRole('button', { name: 'd4' })[0]!)
    await waitFor(() => expect(screen.getAllByRole('button', { name: 'd4' })[0]).toBeInTheDocument())
    spies.setDie.mockResolvedValue({})
  })

  it('keeps a completed rating when the authoritative snapshot is unavailable', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'finish rating' })).toBeInTheDocument())
    spies.rate.mockResolvedValueOnce({ rate: { thread_id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 10, result: 3 }, bootstrap: null })
    await user.click(screen.getByRole('button', { name: 'finish rating' }))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'finish rating' })).not.toBeInTheDocument())
    expect(spies.rate).toHaveBeenCalledTimes(1)
    expect(screen.queryByText(/failed to refresh/i)).not.toBeInTheDocument()
  })

  it('completes simple migration of a pool thread without a page-level refetch', async () => {
    const user = userEvent.setup()
    // The real pending Roll response, not the retired setPending endpoint,
    // marks a series without a known total and triggers simple migration.
    bootstrapData.active_thread = {
      id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2,
      queue_position: 1, total_issues: null, issue_id: 11,
      issue_number: '2', next_issue_id: 12, next_issue_number: '3',
      result: 3,
    }
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'save rating' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'complete simple' })).toBeInTheDocument())
    spies.refetch.mockClear()
    await user.click(screen.getByRole('button', { name: 'complete simple' }))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'complete simple' })).not.toBeInTheDocument())
    // The Rate mutation already published authoritative Roll state.
    expect(spies.rate).toHaveBeenCalledTimes(1)
    expect(spies.refetch).not.toHaveBeenCalled()
  })

  it('never refetches bootstrap for a successful rating', async () => {
    const user = userEvent.setup()
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    spies.refetch.mockClear()
    await user.click(screen.getByRole('button', { name: 'save rating' }))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'save rating' })).not.toBeInTheDocument())
    expect(spies.refetch).not.toHaveBeenCalled()
  })

  it('renders loading and session error recovery states', async () => {
    sessionHook.value = { data: undefined, isPending: true, isError: false, refetch: spies.refetch }
    bootstrapHook.value = { data: undefined, isPending: true, isError: false, refetch: spies.refetch, error: null }
    const { unmount } = render(<RollPage />)
    expect(screen.getByText('Loading...')).toBeInTheDocument()
    unmount()

    sessionHook.value = { data: undefined, isPending: false, isError: true, error: Object.assign(new Error('expired'), { response: { status: 401, data: { detail: 'expired session' } } }), refetch: spies.refetch }
    bootstrapHook.value = { data: undefined, isPending: false, isError: true, error: Object.assign(new Error('expired'), { response: { status: 401, data: { detail: 'expired session' } } }), refetch: spies.refetch }
    const user = userEvent.setup()
    render(<RollPage />)
    expect(screen.getByText('Session Error')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /go to login/i }))
    expect(spies.navigate).toHaveBeenCalledWith('/login')
  })

  it('issues no optional detail fetches on rating entry while rating stays usable (#2764)', async () => {
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    // This page mock stands in for the rating view, so the collapsed optional
    // cards themselves are asserted at the RatingView level. The page-level
    // contract is that rating entry initiates no optional reading-detail
    // requests: the cards stay collapsed until the user opens one.
    expect(relatedApi.readingOrders).not.toHaveBeenCalled()
    expect(relatedApi.connectedThreads).not.toHaveBeenCalled()
  })

  it('restores a pending session into the rating view on initial load', async () => {
    sessionHook.value = {
      data: {
        current_die: 8,
        pending_thread_id: 1,
        last_rolled_result: 4,
        active_thread: { id: 1, title: 'Pending Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 8, last_rolled_result: 4, issue_id: 11, next_issue_id: 12 },
        snoozed_threads: [],
      },
      refetch: spies.refetch,
    }
    bootstrapData.current_die = 8
    bootstrapData.pending_thread_id = 1
    bootstrapData.last_rolled_result = 4
    bootstrapData.active_thread = { id: 1, title: 'Pending Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 8, last_rolled_result: 4, issue_id: 11, next_issue_id: 12 }
    render(<RollPage />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await userEvent.setup().click(screen.getByRole('button', { name: 'save rating' }))
    if (screen.queryByRole('button', { name: 'Roll the dice' })) {
      await userEvent.setup().click(screen.getByRole('button', { name: 'Roll the dice' }))
    }
  })

  it('hydrates all pending-session metadata fields', async () => {
    bootstrapHook.value = {
      data: {
        current_die: 8,
        pending_thread_id: 1,
        last_rolled_result: 4,
        manual_die: null,
        active_thread: {
          id: 1,
          title: 'Complete pending',
          format: 'Comic',
          issues_remaining: 2,
          queue_position: 2,
          total_issues: 8,
          reading_progress: 0.25,
          issue_id: 12,
          issue_number: '4',
          next_issue_id: 13,
          next_issue_number: '5',
          last_rolled_result: 4,
        },
        snoozed_threads: [],
        snoozed_count: 0,
        roll_pool: [{ id: 1, title: 'Complete pending', format: 'Comic' }],
      },
      refetch: spies.refetch,
      isPending: false,
      isError: false,
      error: null,
    }
    render(<RollPage />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Complete pending:4')
    await userEvent.setup().click(screen.getByRole('button', { name: 'save rating' }))
  })

  it('recovers a pending session when neither session nor active-thread metadata exists', async () => {
    bootstrapHook.value = {
      data: {
        current_die: 6,
        pending_thread_id: 99,
        last_rolled_result: null,
        manual_die: null,
        active_thread: null,
        snoozed_threads: [],
        snoozed_count: 0,
        roll_pool: [],
      },
      refetch: spies.refetch,
      isPending: false,
      isError: false,
      error: null,
    }
    render(<RollPage />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await userEvent.setup().click(screen.getByRole('button', { name: 'save rating' }))
  })

  it('hydrates null pending metadata with safe display fallbacks', async () => {
    bootstrapHook.value = {
      data: {
        current_die: 6,
        pending_thread_id: 1,
        last_rolled_result: null,
        manual_die: null,
        active_thread: {
          id: 1,
          title: 'Sparse pending',
          format: null,
          issues_remaining: null,
          queue_position: null,
          total_issues: null,
          reading_progress: null,
          issue_id: null,
          issue_number: null,
          next_issue_id: null,
          next_issue_number: null,
          last_rolled_result: null,
        },
        snoozed_threads: [],
        snoozed_count: 0,
        roll_pool: [{ id: 1, title: 'Sparse pending', format: '' }],
      },
      refetch: spies.refetch,
      isPending: false,
      isError: false,
      error: null,
    }
    render(<RollPage />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
  })

  it('uses the active pending Roll metadata without calling legacy setPending', async () => {
    bootstrapData.active_thread = { id: 1, title: 'Session fallback', format: 'Graphic Novel', issues_remaining: 2, queue_position: 1, total_issues: 5, issue_id: 11, issue_number: '2' }
    bootstrapData.roll_pool = [{ id: 1, title: 'Session fallback', format: 'Graphic Novel' }]
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Session fallback:2'))
    expect(spies.setPending).not.toHaveBeenCalled()
  })

  it('keeps the real Roll rating workspace available after an unsuccessful Save', async () => {
    const user = userEvent.setup()
    spies.rate.mockRejectedValueOnce(new Error('rating save failed'))
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'save rating' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    expect(spies.setPending).not.toHaveBeenCalled()
    errorSpy.mockRestore()
  })

  it('manual Read Now avoids all migration and automatic Roll eligibility prerequisites', async () => {
    const user = userEvent.setup()
    bootstrapData.roll_pool = [{ id: 1, title: 'Saga', format: 'Comic' }]
    render(<RollPage />)
    await user.click(screen.getByRole('button', { name: 'thread' }))
    await user.click(screen.getByRole('button', { name: /Read Now/ }))
    await waitFor(() => expect(screen.getByTestId('manual-rating-stage')).toBeInTheDocument())
    expect(screen.queryByRole('button', { name: 'skip migration' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'complete migration' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('manual-read-error')).not.toBeInTheDocument()
    expect(spies.setPending).not.toHaveBeenCalled()
  })

  it('refreshes matching active metadata and reopens pending rolls', async () => {
    const user = userEvent.setup()
    spies.refetch.mockResolvedValue({ active_thread: { id: 1, issues_remaining: 1, total_issues: 5, queue_position: 2, issue_id: 8, issue_number: '2', next_issue_id: 9, next_issue_number: '3', reading_progress: 0.4, last_rolled_result: 4 } })
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'refresh rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'refresh rating' }))
  })

  it('preserves complete issue metadata through the rating transition', async () => {
    const user = userEvent.setup()
    const completeResponse = {
      thread_id: 1,
      title: 'Saga',
      format: 'Comic',
      issues_remaining: 2,
      queue_position: 1,
      total_issues: 10,
      reading_progress: 0.4,
      issue_id: 8,
      issue_number: '4',
      next_issue_id: 9,
      next_issue_number: '5',
      result: 3,
      last_rolled_result: 3,
    }
    spies.setPending.mockResolvedValueOnce(completeResponse)
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'refresh rating' }))
  })

  it('uses device vibration feedback at the rating threshold', async () => {
    const vibrate = vi.fn()
    Object.defineProperty(navigator, 'vibrate', { configurable: true, value: vibrate })
    const user = userEvent.setup()
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'update rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'threshold rating' }))
    await user.click(screen.getByRole('button', { name: 'save rating' }))
    expect(vibrate).toHaveBeenCalledWith(8)
    expect(vibrate).toHaveBeenCalledWith(20)
  })

  it('scrolls the dice into view when saving a rating and returning to the idle roll state', async () => {
    const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {})
    const user = userEvent.setup()
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'save rating' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument())
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'smooth', block: 'start' })
    scrollIntoView.mockRestore()
  })

  it('scrolls the dice into view when snoozing from the rating view', async () => {
    const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {})
    const user = userEvent.setup()
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'snooze rating' })).toBeInTheDocument())
    // The native snooze completes the pending offer and publishes an idle
    // bootstrap. Without this response transition the pending-session hook
    // correctly reopens the supposedly dismissed rating view.
    spies.snooze.mockImplementationOnce(async () => {
      bootstrapData.pending_thread_id = null
      bootstrapData.active_thread = null
      return { refreshed: true }
    })
    await user.click(screen.getByRole('button', { name: 'snooze rating' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument())
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'smooth', block: 'start' })
    scrollIntoView.mockRestore()
  })

  it('scrolls the dice into view when cancelling a pending rating', async () => {
    const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {})
    const user = userEvent.setup()
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'cancel rating' })).toBeInTheDocument())
    spies.dismissPending.mockImplementationOnce(async () => {
      bootstrapData.pending_thread_id = null
      bootstrapData.active_thread = null
    })
    await user.click(screen.getByRole('button', { name: 'cancel rating' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument())
    expect(scrollIntoView).toHaveBeenCalledWith({ behavior: 'smooth', block: 'start' })
    scrollIntoView.mockRestore()
  })

  it('reports pool and action failures without leaving the page stuck', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    spies.shuffle.mockRejectedValue(new Error('pool failed'))
    render(<RollPage />)
    await userEvent.setup().click(screen.getByRole('button', { name: 'shuffle pool' }))
    await userEvent.setup().click(await screen.findByTestId('confirm-shuffle-queue'))
    await waitFor(() =>
      expect(screen.getByTestId('shuffle-queue-error')).toHaveTextContent(
        'Failed to shuffle pool: pool failed',
      ),
    )

    cleanup()
    spies.setPending.mockResolvedValue({ thread_id: 1, title: 'Saga', format: 'Comic', issues_remaining: 2, queue_position: 1, total_issues: 10 })
    spies.moveFront.mockRejectedValue(new Error('move failed'))
    render(<RollPage />)
    await userEvent.setup().click(screen.getByRole('button', { name: 'thread' }))
    await userEvent.setup().click(screen.getByRole('button', { name: /move to front/i }))
    await waitFor(() => expect(errorSpy).toHaveBeenCalledWith('Action failed:', expect.any(Error)))
    errorSpy.mockRestore()
  })

  it('handles sparse roll metadata and pending-thread fallback selection', async () => {
    sessionData.current_die = 0
    sessionData.last_rolled_result = null
    spies.setPending.mockResolvedValueOnce({
      thread_id: 1, title: 'Sparse', format: 'Comic', issues_remaining: 1,
      queue_position: 1, total_issues: 2, result: undefined, last_rolled_result: 4,
    })
    render(<RollPage />)
    expect(screen.getAllByRole('button', { name: 'd6' })[0]).toBeInTheDocument()
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())

    cleanup()
    bootstrapHook.value = {
      data: { current_die: 6, pending_thread_id: 1, last_rolled_result: null, manual_die: null, active_thread: null, snoozed_threads: [], snoozed_count: 0, roll_pool: [{ id: 1, title: 'Saga', format: 'Comic' }], pool_reason: 'ready' },
      refetch: spies.refetch,
      isPending: false,
      isError: false,
      error: null,
    }
    render(<RollPage />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    bootstrapHook.value = null
    sessionData.current_die = 6
  })

  it('opens a hydrated pending session and recovers pending roll conflicts', async () => {
    bootstrapHook.value = {
      data: {
        current_die: 6,
        pending_thread_id: 1,
        last_rolled_result: 4,
        manual_die: null,
        active_thread: {
          id: 1, title: 'Pending Saga', format: 'Comic', issues_remaining: 2,
          queue_position: 1, total_issues: 8, issue_id: 10, issue_number: '4',
          next_issue_id: 11, next_issue_number: '5', reading_progress: 0.5,
          last_rolled_result: 4,
        },
        snoozed_threads: [],
        snoozed_count: 0,
        roll_pool: [{ id: 1, title: 'Pending Saga', format: 'Comic' }],
      },
      refetch: spies.refetch,
      isPending: false,
      isError: false,
      error: null,
    }
    render(<RollPage />)
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    expect(screen.getByTestId('rating-thread-metadata')).toHaveTextContent('Pending Saga:4')
    cleanup()
    bootstrapHook.value = null
    render(<RollPage />)
    spies.refetch.mockResolvedValueOnce({ pending_thread_id: 1, last_rolled_result: 3, active_thread: { id: 1, title: 'Recovered', format: 'Comic', issues_remaining: 1, queue_position: 1, total_issues: 4 } })
    spies.roll.mockRejectedValueOnce(Object.assign(new Error('pending'), { response: { status: 409, data: { detail: 'pending' } } }))
    vi.useFakeTimers()
    fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
    await act(async () => { await vi.advanceTimersByTimeAsync(1300) })
    vi.useRealTimers()
  })

  it('issues no optional detail fetches on rating entry while rating stays usable (#2764)', async () => {
    render(<RollPage />)
    enterPendingRollRating()
    await waitFor(() => expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument())
    // This page mock stands in for the rating view, so the collapsed optional
    // cards themselves are asserted at the RatingView level. The page-level
    // contract is that rating entry initiates no optional reading-detail
    // requests: the cards stay collapsed until the user opens one.
    expect(relatedApi.readingOrders).not.toHaveBeenCalled()
    expect(relatedApi.connectedThreads).not.toHaveBeenCalled()
  })

  it('retries a non-401 bootstrap error and reopens the roll view', async () => {
    bootstrapHook.value = {
      data: undefined,
      isPending: false,
      isError: true,
      error: Object.assign(new Error('boom'), { response: { status: 500, data: { detail: 'server down' } } }),
      refetch: spies.refetch,
    }
    render(<RollPage />)
    expect(screen.getByText('Session Error')).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: /retry/i }))
    expect(spies.refetch).toHaveBeenCalled()
  })

  it('does not query blocking info for the retired Roll exclusion sections', async () => {
    threadData.push({ id: 2, title: 'Blocked', format: 'Comic', status: 'active', is_blocked: true })
    relatedApi.batchBlockingInfo.mockReset().mockRejectedValue(new Error('blocking down'))
    render(<RollPage />)
    expect(screen.getByRole('button', { name: 'Roll the dice' })).toBeInTheDocument()
    expect(relatedApi.batchBlockingInfo).not.toHaveBeenCalled()
    expect(screen.queryByText(/series waiting for earlier issues/i)).not.toBeInTheDocument()
    threadData.splice(1)
  })

  it('selects a die from the mobile die modal without an Auto option', async () => {
    render(<RollPage />)
    await userEvent.setup().click(screen.getByRole('button', { name: /^current die d6$/i }))
    const autoModal = screen.getByRole('heading', { name: 'Select Die' }).closest('section')!
    expect(within(autoModal).queryByRole('button', { name: 'Auto' })).not.toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: 'close modal' }))

    await userEvent.setup().click(screen.getByRole('button', { name: /^current die d6$/i }))
    const dieModal = screen.getByRole('heading', { name: 'Select Die' }).closest('section')!
    await userEvent.setup().click(within(dieModal).getByRole('button', { name: 'd4' }))
    expect(spies.setDie).toHaveBeenCalledWith(4)
  })

  it('recovers a roll conflict from roll-pool metadata when active thread does not match', async () => {
    bootstrapHook.value = null
    render(<RollPage />)
    spies.refetch.mockResolvedValueOnce({
      pending_thread_id: 3,
      last_rolled_result: 5,
      active_thread: { id: 9, title: 'Other', format: 'Comic', issues_remaining: 1, queue_position: 1, total_issues: 4 },
      roll_pool: [{ id: 3, title: 'Pool Thread', format: 'Comic' }],
    })
    spies.roll.mockRejectedValueOnce(Object.assign(new Error('pending'), { response: { status: 409, data: { detail: 'pending' } } }))
    vi.useFakeTimers()
    fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
    await act(async () => { await vi.advanceTimersByTimeAsync(1300) })
    await act(async () => { await Promise.resolve(); await Promise.resolve() })
    expect(screen.getByRole('button', { name: 'save rating' })).toBeInTheDocument()
    vi.useRealTimers()
  })

  it('renders a manual die choice and a failed die change in the modal', async () => {
    bootstrapData.manual_die = 4
    dieStateHook.value = {
      // Selected die is scoped-only (#4352): drive d4 from die-state.
      data: { die: 4, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
      isError: false,
    }
    render(<RollPage />)
    expect(screen.queryByRole('button', { name: 'Auto' })).not.toBeInTheDocument()

    await userEvent.setup().click(screen.getByRole('button', { name: /^current die d4$/i }))
    const modal = screen.getByRole('heading', { name: 'Select Die' }).closest('section')!
    spies.setDie.mockRejectedValueOnce(new Error('die failed'))
    await userEvent.setup().click(within(modal).getByRole('button', { name: 'd4' }))
    expect(spies.setDie).toHaveBeenCalledWith(4)
    expect(screen.getByRole('heading', { name: 'Select Die' })).toBeInTheDocument()
    bootstrapData.manual_die = null
  })
})

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, expect, it, vi } from 'vitest'
import { BrowserRouter } from 'react-router-dom'
import QueuePage from '../pages/QueuePage'
import { ToastProvider } from '../contexts/ToastProvider'
import {
  useCreateThread,
  useDeleteThread,
  useReactivateThread,
  useUpdateThread,
} from '../hooks/useThread'
import {
  useMoveToBack,
  useMoveToFront,
  useMoveToPosition,
  useQueueThreads,
  useShuffleQueue,
} from '../hooks/useQueue'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { useCompletedThreads } from '../hooks/useCompletedThreads'
import { useReadingBoundaries } from '../hooks/useReadingBoundaries'
import { useSnooze } from '../hooks/useSnooze'
import { issuesApi } from '../services/api-issues'
import { useBugReportRestore } from '../contexts/useBugReportRestore'
import { issueCardsApi } from '../services/issueCardsApi'
import {
  readRollPendingSelection,
  rollPendingSelectionStorageKey,
  writeRollPendingSelection,
} from '../state/rollPendingSelection'

vi.mock('../hooks/useCompletedThreads', () => ({
  useCompletedThreads: vi.fn(() => ({
    threads: [], hasNextPage: false, isLoadingMore: false, isError: false,
    loadMore: vi.fn(), retry: vi.fn(),
  })),
}))

vi.mock('../hooks/useThread', () => ({
  useExcludeThread: vi.fn(() => ({ mutate: vi.fn(), isPending: false, isError: false })),
  useCreateThread: vi.fn(),
  useUpdateThread: vi.fn(),
  useDeleteThread: vi.fn(),
  useReactivateThread: vi.fn(),
}))

vi.mock('../hooks/useQueue', () => ({
  useExcludedThreads: vi.fn(() => ({ threads: [], isPending: false, isError: false })),
  useRestoreThread: vi.fn(() => ({ mutate: vi.fn(), isPending: false, isError: false })),
  useRestoreExclusionGroup: vi.fn(() => ({ mutate: vi.fn(), isPending: false, isError: false })),
  useMoveToFront: vi.fn(),
  useMoveToBack: vi.fn(),
  useMoveToPosition: vi.fn(),
  useQueueThreads: vi.fn(),
  useShuffleQueue: vi.fn(),
}))

vi.mock('../hooks/useRollBootstrap', () => ({
  useRollBootstrap: vi.fn(),
}))

vi.mock('../hooks/useSnooze', () => ({
  useSnooze: vi.fn(),
}))

vi.mock('../hooks/useQueueBlockingInfo', () => ({
  useQueueBlockingInfo: vi.fn(() => ({})),
}))

vi.mock('../hooks/useReadingBoundaries', () => ({
  useReadingBoundaries: vi.fn(),
}))

vi.mock('../services/api-threads', () => ({
  threadsApi: {},
}))

vi.mock('../services/api-dependencies', () => ({
  dependenciesApi: {
    listBlockedThreadIds: vi.fn().mockResolvedValue([]),
    getBlockingInfo: vi.fn().mockResolvedValue({ blocking_reasons: [] }),
  },
}))

vi.mock('../services/api-issues', () => ({
  issuesApi: {
    create: vi.fn().mockResolvedValue({ issues: [] }),
    list: vi.fn().mockResolvedValue({ issues: [], total_count: 0, page_size: 1, next_page_token: null }),
    markRead: vi.fn().mockResolvedValue(undefined),
    bulkMarkRead: vi.fn().mockResolvedValue(undefined),
    bulkMarkUnread: vi.fn().mockResolvedValue(undefined),
    migrateThread: vi.fn().mockResolvedValue({}),
  },
}))

// Heavy provider-intelligence surfaces stay out of this test; the assertion
// targets the shared direct-issue card, which is the onSaved seam.
vi.mock('../pages/RollPage/components/ComicIdentity', () => ({
  ComicIdentity: () => <div data-testid="direct-read-identity" />,
}))
vi.mock('../components/Tags/TagSection', () => ({
  TagSection: () => <div data-testid="direct-read-tags" />,
}))
vi.mock('../hooks/useComicVineIssueIntelligence', () => ({
  useComicVineIssueIntelligence: () => ({
    metadata: null,
    isLoading: false,
    isError: false,
    error: null,
    refetch: vi.fn(),
  }),
}))

vi.mock('../services/api-roll', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../services/api-roll')>()),
  rollApi: {
    reroll: vi.fn(),
    isTemporarilySnoozed: vi.fn().mockReturnValue(false),
    unsnoozeTemporary: vi.fn(),
  },
}))

vi.mock('../contexts/useBugReportRestore', () => ({
  useBugReportRestore: vi.fn(),
}))

vi.mock('../contexts/useToast', () => ({
  useToast: vi.fn(() => ({ showToast: vi.fn(), removeToast: vi.fn(), toasts: [] })),
}))

// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseQueueThreads = vi.mocked(useQueueThreads) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseCompletedThreads = vi.mocked(useCompletedThreads) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseCreateThread = vi.mocked(useCreateThread) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseUpdateThread = vi.mocked(useUpdateThread) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseDeleteThread = vi.mocked(useDeleteThread) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseReactivateThread = vi.mocked(useReactivateThread) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseMoveToFront = vi.mocked(useMoveToFront) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseMoveToBack = vi.mocked(useMoveToBack) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseMoveToPosition = vi.mocked(useMoveToPosition) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseShuffleQueue = vi.mocked(useShuffleQueue) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseRollBootstrap = vi.mocked(useRollBootstrap) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseReadingBoundaries = vi.mocked(useReadingBoundaries) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseBugReportRestore = vi.mocked(useBugReportRestore) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedUseSnooze = vi.mocked(useSnooze) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so the test can stub partial returns
const mockedIssuesApi = vi.mocked(issuesApi) as any

// SAFETY: vi.spyOn returns a typed mock of the issue-card writer; this suite
// stubs it so the direct read/rate save never reaches the network.
const patchIssue = vi.spyOn(issueCardsApi, 'patchIssue')
const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

beforeEach(() => {
  localStorage.clear()
  patchIssue.mockReset()
  fetchCards.mockReset()
  // SAFETY: The test-only hook mock supplies a bounded completed-series fixture.
  mockedUseCompletedThreads.mockReturnValue({
    threads: [], hasNextPage: false, isLoadingMore: false, isError: false,
    loadMore: vi.fn(), retry: vi.fn(),
  } as never)
  mockedUseQueueThreads.mockReturnValue({
    data: [
      { id: 1, title: 'Saga', status: 'active', queue_position: 1, issues_remaining: 5, total_issues: null, is_blocked: false, blocking_reasons: [] },
      { id: 2, title: 'Descender', status: 'completed', issues_remaining: 0 },
    ],
    isPending: false,
    refetch: vi.fn(),
  })
  mockedUseCreateThread.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseUpdateThread.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseDeleteThread.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseReactivateThread.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseMoveToFront.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseMoveToBack.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseMoveToPosition.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseShuffleQueue.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseRollBootstrap.mockReturnValue({ data: { snoozed_threads: [] }, refetch: vi.fn() })
  mockedUseSnooze.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseReadingBoundaries.mockReturnValue({
    data: { threads: {} }, isPending: false, isError: false, refetch: vi.fn(),
  })
  mockedUseBugReportRestore.mockReturnValue({
    setRestoreAction: vi.fn(), clearRestoreAction: vi.fn(), restoreLastView: vi.fn(),
  })
})

function renderQueuePage() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={queryClient}>
      <BrowserRouter>
        <ToastProvider>
          <QueuePage />
        </ToastProvider>
      </BrowserRouter>
    </QueryClientProvider>,
  )
}

it('shows the pending series another tab rolled and follows that tab live', async () => {
  // Same-tab case: the Roll page already seeded the store before Queue mounted.
  writeRollPendingSelection(null, { threadId: 1, title: 'Saga' })
  const user = userEvent.setup()
  renderQueuePage()

  await user.click(screen.getAllByRole('button', { name: /series actions/i })[0])
  expect(screen.getByRole('menuitem', { name: /^snooze$/i })).toBeEnabled()

  // Second tab: a different tab owns the selection. Its write reaches this tab
  // as a `storage` event, and the Queue row must follow it live.
  const key = rollPendingSelectionStorageKey(null)
  localStorage.setItem(key, JSON.stringify({ threadId: 2, title: 'Descender', issuesRemaining: 3, queuePosition: 2 }))
  window.dispatchEvent(new StorageEvent('storage', { key }))

  await waitFor(() => {
    expect(screen.getByRole('menuitem', { name: /^snooze$/i })).toBeDisabled()
  })
})

it('clears the browser-owned pending selection when the pending issue is rated from Queue', async () => {
  // The Roll page seeded this selection; Queue must read the same store,
  // open the same pending issue, and clear it on a successful save (#6493/#6494).
  writeRollPendingSelection(null, { threadId: 1, issueId: 66, title: 'Saga' })
  mockedIssuesApi.list.mockResolvedValue({
    issues: [{ id: 66, thread_id: 1, issue_number: '1', status: 'unread' }],
    total_count: 1,
    page_size: 1,
    next_page_token: null,
  })
  fetchCards.mockResolvedValue([])
  patchIssue.mockResolvedValue({
    issue: {
      issue_id: 66, thread_id: 1, thread_title: 'Saga', issue_number: '1',
      status: 'read', rating: 3.5, mapping_state: 'unmapped', has_confirmed_identity: false,
    },
    thread: { thread_id: 1, issues_remaining: 4, status: 'active' },
    read_event_created: true, rating_event_created: true, replayed: false,
  })

  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const user = userEvent.setup()
  render(
    <QueryClientProvider client={queryClient}>
      <BrowserRouter>
        <ToastProvider>
          <QueuePage />
        </ToastProvider>
      </BrowserRouter>
    </QueryClientProvider>,
  )

  // The pending issue must be the exact issue Queue resolves for the row.
  await user.click(screen.getAllByLabelText('Read & Rate')[0])
  const card = await screen.findByTestId('comic-issue-card')
  await user.click(within(card).getByRole('button', { name: /read now/i }))
  await user.click(await screen.findByRole('button', { name: /mark read & save/i }))

  await waitFor(() => {
    expect(readRollPendingSelection(null)).toBeNull()
  })
  expect(patchIssue).toHaveBeenCalledWith(66, expect.objectContaining({ status: 'read', rating: 3.5 }))
})

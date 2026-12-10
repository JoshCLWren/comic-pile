import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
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
import { useBugReportRestore } from '../contexts/useBugReportRestore'
import { issuesApi } from '../services/api-issues'
import { issueCardsApi } from '../services/issueCardsApi'
import { writeRollPendingSelection } from '../state/rollPendingSelection'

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

// The Queue renders canonical reading boundaries for every visible row. These
// page tests exercise queue behaviour, so the batch answer is stubbed instead of
// reaching the network; the default mirrors a deployment without the canonical
// evaluator, which keeps the legacy blocking fallback in play.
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
    list: vi.fn().mockResolvedValue({ issues: [] }),
    markRead: vi.fn().mockResolvedValue(undefined),
    bulkMarkRead: vi.fn().mockResolvedValue(undefined),
    bulkMarkUnread: vi.fn().mockResolvedValue(undefined),
    migrateThread: vi.fn().mockResolvedValue({}),
  },
}))

vi.mock('../services/issueCardsApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/issueCardsApi')>()
  return {
    ...actual,
    issueCardsApi: {
      ...actual.issueCardsApi,
      patchIssue: vi.fn().mockResolvedValue({ issue: { issue_id: 700 } }),
      fetchCards: vi.fn().mockResolvedValue([]),
    },
  }
})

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


// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseQueueThreads = vi.mocked(useQueueThreads) as any
const mockedUseCompletedThreads = vi.mocked(useCompletedThreads)
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseCreateThread = vi.mocked(useCreateThread) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseUpdateThread = vi.mocked(useUpdateThread) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseDeleteThread = vi.mocked(useDeleteThread) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseReactivateThread = vi.mocked(useReactivateThread) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseMoveToFront = vi.mocked(useMoveToFront) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseMoveToBack = vi.mocked(useMoveToBack) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseMoveToPosition = vi.mocked(useMoveToPosition) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseShuffleQueue = vi.mocked(useShuffleQueue) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseRollBootstrap = vi.mocked(useRollBootstrap) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseReadingBoundaries = vi.mocked(useReadingBoundaries) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseBugReportRestore = vi.mocked(useBugReportRestore) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseSnooze = vi.mocked(useSnooze) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedIssuesApi = vi.mocked(issuesApi) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedIssueCardsApi = vi.mocked(issueCardsApi) as any

beforeEach(() => {
  localStorage.clear()
  // Completed rows come from the independent Rust collection, never the active Queue response.
  // SAFETY: The test-only hook mock supplies a bounded completed-series fixture with required display and paging fields.
  mockedUseCompletedThreads.mockReturnValue({
    // SAFETY: This completed-series fixture contains the fields used by the Queue rendering tests.
    threads: [{ id: 2, title: 'Descender', status: 'completed', issues_remaining: 0 }],
    hasNextPage: false,
    isLoadingMore: false,
    isError: false,
    loadMore: vi.fn(),
    retry: vi.fn(),
  // SAFETY: The mock intentionally substitutes a partial, owner-scoped completed collection.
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
  mockedUseRollBootstrap.mockReturnValue({
    data: { snoozed_threads: [] },
    refetch: vi.fn(),
  })
  mockedUseSnooze.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseReadingBoundaries.mockReturnValue({
    data: { threads: {} },
    isPending: false,
    isError: false,
    refetch: vi.fn(),
  })
  mockedUseBugReportRestore.mockReturnValue({
    setRestoreAction: vi.fn(),
    clearRestoreAction: vi.fn(),
    restoreLastView: vi.fn(),
  })
})

describe('Roll-owned pending selection (#6494)', () => {
  it('shows the pending issue Roll selected and clears it when rated from Queue', async () => {
    // Roll (or another tab) selected pending thread 1; the browser store is shared
    // across tabs, so Queue reads the same pending issue.
    writeRollPendingSelection(null, {
      threadId: 1,
      title: 'Saga',
      issueId: 700,
      result: null,
      issuesRemaining: 5,
      queuePosition: 1,
      totalIssues: 5,
      readingProgress: null,
      issueNumber: '1',
      issueNumberAlias: null,
      providerIssueNumber: null,
      nextIssueId: null,
      nextIssueNumber: null,
      explanation: null,
    })

    mockedUseRollBootstrap.mockReturnValue({
      data: { snoozed_threads: [] },
      refetch: vi.fn(),
    })
    mockedUseQueueThreads.mockReturnValue({
      data: [
        { id: 1, title: 'Saga', status: 'active', queue_position: 1, issues_remaining: 5, total_issues: 5, is_blocked: false, blocking_reasons: [] },
      ],
      isPending: false,
      refetch: vi.fn(),
    })
    // The direct-read panel resolves the next unread issue so its editor can save.
    mockedIssuesApi.list.mockResolvedValueOnce({ issues: [{ id: 700, thread_id: 1, status: 'unread', issue_number: '1' }] })
    mockedIssueCardsApi.patchIssue.mockResolvedValue({ issue: { issue_id: 700 } })

    const user = userEvent.setup()
    render(
      <BrowserRouter>
        <ToastProvider>
          <QueuePage />
        </ToastProvider>
      </BrowserRouter>
    )

    // Queue shows thread 1 as the pending series: its Snooze is available.
    await user.click(screen.getAllByRole('button', { name: /series actions/i })[0])
    expect(screen.getByRole('menuitem', { name: /^snooze$/i })).toBeEnabled()

    // Opening the issue card and saving rates the pending issue: the direct
    // save path is invoked for the pending issue id, which clears the
    // browser-owned pending selection (clearing behaviour is unit-tested in
    // rollPendingSelection.test.ts).
    await user.click(screen.getByText('Read / Rate / Map issue'))
    await waitFor(() => expect(screen.getByRole('button', { name: /Read now/i })).toBeEnabled())
    await user.click(screen.getByRole('button', { name: /Read now/i }))
    await user.click(screen.getByRole('button', { name: /mark read & save/i }))

    await waitFor(() => {
      expect(mockedIssueCardsApi.patchIssue).toHaveBeenCalledWith(700, expect.objectContaining({ status: 'read' }))
    })
  })
})


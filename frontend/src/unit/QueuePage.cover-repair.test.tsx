import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { BrowserRouter } from 'react-router-dom'
import QueuePage from '../pages/QueuePage'
import { ToastProvider } from '../contexts/ToastProvider'
import { useCreateThread, useReactivateThread, useUpdateThread } from '../hooks/useThread'
import { useMoveToPosition, useQueueThreads, useShuffleQueue } from '../hooks/useQueue'
import { useRollBootstrap } from '../hooks/useRollBootstrap'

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

vi.mock('../hooks/useRollBootstrap', () => ({ useRollBootstrap: vi.fn() }))
vi.mock('../hooks/useSnooze', () => ({ useSnooze: vi.fn(), useUnsnooze: vi.fn() }))
vi.mock('../hooks/useQueueBlockingInfo', () => ({ useQueueBlockingInfo: vi.fn(() => ({})) }))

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
    markRead: vi.fn().mockResolvedValue(undefined),
    bulkMarkRead: vi.fn().mockResolvedValue(undefined),
    bulkMarkUnread: vi.fn().mockResolvedValue(undefined),
    migrateThread: vi.fn().mockResolvedValue({}),
  },
}))

vi.mock('../contexts/useBugReportRestore', () => ({
  useBugReportRestore: vi.fn(() => ({
    setRestoreAction: vi.fn(),
    clearRestoreAction: vi.fn(),
    restoreLastView: vi.fn(),
  })),
}))

vi.mock('../contexts/useToast', () => ({
  useToast: vi.fn(() => ({ showToast: vi.fn(), removeToast: vi.fn(), toasts: [] })),
}))

vi.mock('../pages/QueuePage/QueueModals', () => ({ QueueModals: () => null }))

vi.mock('../pages/QueuePage/useQueueFilters', () => ({
  useQueueFilters: vi.fn(() => ({
    activeThreads: [],
    completedThreads: [],
    filteredThreads: [],
  })),
}))

vi.mock('../pages/QueuePage/useQueueThreadCards', () => ({
  useQueueThreadCards: vi.fn(() => ({
    renderThreadCard: () => null,
    boundaryError: null,
    retryBoundaries: vi.fn(),
  })),
}))

vi.mock('../pages/QueuePage/useQueueThreadActions', () => ({
  useQueueThreadActions: vi.fn(() => ({
    requestShuffle: vi.fn(),
    reorderError: null,
  })),
}))

function renderQueue() {
  return render(
    <BrowserRouter>
      <ToastProvider>
        <QueuePage />
      </ToastProvider>
    </BrowserRouter>,
  )
}

describe('Queue bulk cover repair wiring', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    sessionStorage.clear()

    vi.mocked(useQueueThreads).mockReturnValue({
      data: [],
      isPending: false,
      isError: false,
      nextPageToken: null,
      loadMore: vi.fn(),
      activeCount: 0,
      resultCountText: '0 of 0 series',
    } as never)

    vi.mocked(useCreateThread).mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
    vi.mocked(useUpdateThread).mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
    vi.mocked(useReactivateThread).mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
    vi.mocked(useMoveToPosition).mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
    vi.mocked(useShuffleQueue).mockReturnValue({ mutate: vi.fn(), isPending: false } as never)
    vi.mocked(useRollBootstrap).mockReturnValue({
      data: { snoozed_threads: [] },
      refetch: vi.fn(),
    } as never)
  })

  it('offers the bulk action only while the missing-cover filter is active', async () => {
    const user = userEvent.setup()
    renderQueue()

    expect(screen.queryByTestId('queue-bulk-cover-repair')).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Missing covers' }))

    expect(screen.getByTestId('queue-bulk-cover-repair')).toBeInTheDocument()
    expect(screen.getByTestId('queue-bulk-cover-start')).toHaveTextContent('Repair covers')

    await user.click(screen.getByRole('button', { name: 'All' }))

    expect(screen.queryByTestId('queue-bulk-cover-repair')).not.toBeInTheDocument()
  })
})

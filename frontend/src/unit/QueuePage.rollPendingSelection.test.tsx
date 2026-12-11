/**
 * #6494 — Queue reads the browser-owned Roll pending selection.
 *
 * The pending series the Queue renders from is the selection a Roll offer wrote
 * into partitioned local storage (#6493), not the Bootstrap pending pointer.
 * A Queue read/rating of that exact issue clears the same store, so the Roll
 * page stops offering it too.
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { BrowserRouter } from 'react-router-dom'
import QueuePage from '../pages/QueuePage'
import { ToastProvider } from '../contexts/ToastProvider'
import { useCompletedThreads } from '../hooks/useCompletedThreads'
import { useCreateThread, useDeleteThread, useReactivateThread, useUpdateThread } from '../hooks/useThread'
import { useMoveToBack, useMoveToFront, useMoveToPosition, useQueueThreads, useShuffleQueue } from '../hooks/useQueue'
import { useRollBootstrap } from '../hooks/useRollBootstrap'
import { useQueueBlockingInfo } from '../hooks/useQueueBlockingInfo'
import { useReadingBoundaries } from '../hooks/useReadingBoundaries'
import { useBugReportRestore } from '../contexts/useBugReportRestore'
import { SNOOZE_REQUIRES_PENDING_SERIES_REASON } from '../components/snoozeAvailability'
import {
  clearRollPendingSelectionForIssue,
  readRollPendingSelection,
  rollPendingSelectionStorageKey,
  writeRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'
import type { RollResponse } from '../types'

const PENDING_USER_ID = 1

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
    markRead: vi.fn().mockResolvedValue(undefined),
    bulkMarkRead: vi.fn().mockResolvedValue(undefined),
    bulkMarkUnread: vi.fn().mockResolvedValue(undefined),
    migrateThread: vi.fn().mockResolvedValue({}),
  },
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

const mockedUseQueueThreads = vi.mocked(useQueueThreads) as unknown as {
  mockReturnValue: (value: unknown) => void
  mockImplementation: (fn: (...args: never[]) => unknown) => void
}
const mockedUseRollBootstrap = vi.mocked(useRollBootstrap) as unknown as {
  mockReturnValue: (value: unknown) => void
}
const mockedUseReadingBoundaries = vi.mocked(useReadingBoundaries) as unknown as {
  mockReturnValue: (value: unknown) => void
}
const mockedUseBugReportRestore = vi.mocked(useBugReportRestore) as unknown as {
  mockReturnValue: (value: unknown) => void
}
const mockedUseCompletedThreads = vi.mocked(useCompletedThreads) as unknown as {
  mockReturnValue: (value: unknown) => void
}
const mockedUseCreateThread = vi.mocked(useCreateThread) as unknown as { mockReturnValue: (value: unknown) => void }
const mockedUseUpdateThread = vi.mocked(useUpdateThread) as unknown as { mockReturnValue: (value: unknown) => void }
const mockedUseDeleteThread = vi.mocked(useDeleteThread) as unknown as { mockReturnValue: (value: unknown) => void }
const mockedUseReactivateThread = vi.mocked(useReactivateThread) as unknown as { mockReturnValue: (value: unknown) => void }
const mockedUseMoveToFront = vi.mocked(useMoveToFront) as unknown as { mockReturnValue: (value: unknown) => void }
const mockedUseMoveToBack = vi.mocked(useMoveToBack) as unknown as { mockReturnValue: (value: unknown) => void }
const mockedUseMoveToPosition = vi.mocked(useMoveToPosition) as unknown as { mockReturnValue: (value: unknown) => void }
const mockedUseShuffleQueue = vi.mocked(useShuffleQueue) as unknown as { mockReturnValue: (value: unknown) => void }

function renderQueue() {
  return render(
    <BrowserRouter>
      <ToastProvider>
        <QueuePage />
      </ToastProvider>
    </BrowserRouter>
  )
}

function offerResponse(overrides: Partial<RollResponse> = {}): RollResponse {
  return {
    thread_id: 1,
    title: 'Saga',
    issues_remaining: 3,
    queue_position: 1,
    die_size: 6,
    result: 4,
    offset: 0,
    snoozed_count: 0,
    issue_id: 700,
    issue_number: '4',
    next_issue_id: 701,
    next_issue_number: '5',
    total_issues: 12,
    reading_progress: '25.0%',
    ...overrides,
  }
}

beforeEach(() => {
  localStorage.clear()
  mockedUseCompletedThreads.mockReturnValue({
    threads: [], hasNextPage: false, isLoadingMore: false, isError: false,
    loadMore: vi.fn(), retry: vi.fn(),
  })
  mockedUseQueueThreads.mockReturnValue({
    data: [
      { id: 1, title: 'Saga', status: 'active', queue_position: 1, issues_remaining: 5, total_issues: null, is_blocked: false, blocking_reasons: [] },
      { id: 2, title: 'Descender', status: 'active', queue_position: 2, issues_remaining: 7, total_issues: null, is_blocked: false, blocking_reasons: [] },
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
  // Bootstrap still owns the snoozed list; the pending series does not come
  // from it any more (#6494).
  mockedUseRollBootstrap.mockReturnValue({ data: { snoozed_threads: [] }, refetch: vi.fn() })
  mockedUseReadingBoundaries.mockReturnValue({
    data: { threads: {} }, isPending: false, isError: false, refetch: vi.fn(),
  })
  mockedUseBugReportRestore.mockReturnValue({
    setRestoreAction: vi.fn(), clearRestoreAction: vi.fn(), restoreLastView: vi.fn(),
  })
})

describe('Queue reads the browser-owned Roll pending selection (#6494)', () => {
  it('shows the same pending series the Roll page selected', async () => {
    act(() => {
      writeRollPendingSelectionFromOffer(PENDING_USER_ID, offerResponse())
    })
    const user = userEvent.setup()
    renderQueue()

    // The pending series can be snoozed; any other series cannot.
    const [sagaActions, descenderActions] = screen.getAllByRole('button', { name: /series actions/i })
    await user.click(sagaActions)
    expect(screen.getByRole('menuitem', { name: /^snooze$/i })).toBeEnabled()

    await user.click(descenderActions)
    const otherSnooze = screen.getByRole('menuitem', { name: /^snooze$/i })
    expect(otherSnooze).toBeDisabled()
    expect(otherSnooze).toHaveAttribute('title', SNOOZE_REQUIRES_PENDING_SERIES_REASON)
  })

  it('sees the pending series a second tab selected, and its clearing', async () => {
    renderQueue()

    const [sagaActions] = screen.getAllByRole('button', { name: /series actions/i })
    fireEvent.click(sagaActions)
    expect(screen.getByRole('menuitem', { name: /^snooze$/i })).toBeDisabled()

    // Tab A (the Roll page) selects series 2; tab B hears the storage event.
    act(() => {
      writeRollPendingSelectionFromOffer(PENDING_USER_ID, offerResponse({ thread_id: 2, title: 'Descender' }))
      window.dispatchEvent(
        new StorageEvent('storage', {
          key: rollPendingSelectionStorageKey(PENDING_USER_ID),
          newValue: JSON.stringify({ threadId: 2 }),
        }),
      )
    })

    await waitFor(() => {
      const reopened = screen.getAllByRole('button', { name: /series actions/i })
      fireEvent.click(reopened[reopened.length - 1])
      expect(screen.getByRole('menuitem', { name: /^snooze$/i })).toBeEnabled()
    })

    // A Queue read/rating of that exact issue clears the store in this tab too.
    act(() => {
      clearRollPendingSelectionForIssue(PENDING_USER_ID, offerResponse().issue_id)
    })
    await waitFor(() => expect(readRollPendingSelection(PENDING_USER_ID)).toBeNull())
  })
})
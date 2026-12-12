/**
 * #6494 — Queue reads the browser-owned Roll pending selection.
 *
 * The pending series the Queue renders from is the selection a Roll offer wrote
 * into partitioned local storage (#6493), not the Bootstrap pending pointer. A
 * Queue read/rating of that exact issue clears the same store, so the Roll page
 * stops offering it too.
 */
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { BrowserRouter } from 'react-router-dom'
import QueuePage from '../pages/QueuePage'
import { AuthContext } from '../contexts/AuthContext'
import type { AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import { ToastProvider } from '../contexts/ToastProvider'
import { useCompletedThreads } from '../hooks/useCompletedThreads'
import { useQueueThreads } from '../hooks/useQueue'
import { useMoveToBack, useMoveToFront, useMoveToPosition, useShuffleQueue } from '../hooks/useQueue'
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
/** Exact owned issue the Roll offer selected, read/rated from the Queue. */
const ROLLED_ISSUE_ID = 700

vi.mock('../hooks/useCompletedThreads', () => ({
  useCompletedThreads: vi.fn(() => ({
    threads: [], hasNextPage: false, isLoadingMore: false, isError: false,
    loadMore: vi.fn(), retry: vi.fn(),
  })),
}))

vi.mock('../hooks/useThread', () => ({
  useExcludeThread: vi.fn(() => ({ mutate: vi.fn(), isPending: false, isError: false })),
  useCreateThread: vi.fn(() => ({ mutate: vi.fn(), isPending: false })),
  useUpdateThread: vi.fn(() => ({ mutate: vi.fn(), isPending: false })),
  useDeleteThread: vi.fn(() => ({ mutate: vi.fn(), isPending: false })),
  useReactivateThread: vi.fn(() => ({ mutate: vi.fn(), isPending: false })),
}))

vi.mock('../hooks/useQueue', () => ({
  useExcludedThreads: vi.fn(() => ({ threads: [], isPending: false, isError: false })),
  useRestoreThread: vi.fn(() => ({ mutate: vi.fn(), isPending: false, isError: false })),
  useRestoreExclusionGroup: vi.fn(() => ({ mutate: vi.fn(), isPending: false, isError: false })),
  useMoveToFront: vi.fn(() => ({ mutate: vi.fn(), isPending: false })),
  useMoveToBack: vi.fn(() => ({ mutate: vi.fn(), isPending: false })),
  useMoveToPosition: vi.fn(() => ({ mutate: vi.fn(), isPending: false })),
  useQueueThreads: vi.fn(),
  useShuffleQueue: vi.fn(() => ({ mutate: vi.fn(), isPending: false })),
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

// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseQueueThreads = vi.mocked(useQueueThreads) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseMoveToFront = vi.mocked(useMoveToFront) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseMoveToBack = vi.mocked(useMoveToBack) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseMoveToPosition = vi.mocked(useMoveToPosition) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseShuffleQueue = vi.mocked(useShuffleQueue) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseReadingBoundaries = vi.mocked(useReadingBoundaries) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseBugReportRestore = vi.mocked(useBugReportRestore) as any
// SAFETY: vi.mocked returns strict hook types; cast to any so tests can stub partial returns
const mockedUseCompletedThreads = vi.mocked(useCompletedThreads) as any

// SAFETY: the Queue only reads the signed-in user id from auth.
const AUTH_VALUE = cast<AuthContextValue>({
  authState: { status: 'authenticated', isLoading: false, user: { id: PENDING_USER_ID } },
  isAuthenticated: true,
  isLoading: false,
  user: { id: PENDING_USER_ID },
})

function renderQueue() {
  return render(
    <BrowserRouter>
      <AuthContext.Provider value={AUTH_VALUE}>
        <ToastProvider>
          <QueuePage />
        </ToastProvider>
      </AuthContext.Provider>
    </BrowserRouter>
  )
}

/** One `POST /v2/roll/offer` response, exactly as the Roll page seeds from it. */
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
    issue_id: ROLLED_ISSUE_ID,
    issue_number: '4',
    next_issue_id: 701,
    next_issue_number: '5',
    total_issues: 12,
    reading_progress: '25.0%',
    ...overrides,
  }
}

/** Opens one row's action menu; only one Queue row menu is open at a time. */
async function openSnoozeEntry(rowIndex: number) {
  const user = userEvent.setup()
  const triggers = screen.getAllByRole('button', { name: /series actions/i })
  await user.click(triggers[rowIndex])
  return screen.getByRole('menuitem', { name: /^snooze$/i })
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
  mockedUseMoveToFront.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseMoveToBack.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseMoveToPosition.mockReturnValue({ mutate: vi.fn(), isPending: false })
  mockedUseShuffleQueue.mockReturnValue({ mutate: vi.fn(), isPending: false })
  // Bootstrap still owns the snoozed list and the user identity the pending
  // store is partitioned by; the pending series no longer comes from it (#6494).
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
    renderQueue()

    // The rolled series can be snoozed; any other series cannot.
    expect(await openSnoozeEntry(0)).toBeEnabled()
    expect(await openSnoozeEntry(1)).toBeDisabled()
    expect(screen.getByRole('menuitem', { name: /^snooze$/i }))
      .toHaveAttribute('title', SNOOZE_REQUIRES_PENDING_SERIES_REASON)
  })

  it('sees the pending series a second tab selected, through the storage event', async () => {
    renderQueue()
    expect(await openSnoozeEntry(0)).toBeDisabled()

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
      expect(readRollPendingSelection(PENDING_USER_ID)?.threadId).toBe(2)
    })
    expect(await openSnoozeEntry(1)).toBeEnabled()
  })

  it('clears the pending series for both surfaces once its issue is read or rated', async () => {
    act(() => {
      writeRollPendingSelectionFromOffer(PENDING_USER_ID, offerResponse())
    })
    renderQueue()
    expect(await openSnoozeEntry(0)).toBeEnabled()

    // A Queue read/rating commits: the store clears for the exact issue (the
    // write path itself is covered by useComicIssueActions.pending-selection).
    act(() => {
      clearRollPendingSelectionForIssue(PENDING_USER_ID, ROLLED_ISSUE_ID)
    })

    // The open row menu re-derives from the store, and the store is empty.
    await waitFor(() => {
      expect(screen.getByRole('menuitem', { name: /^snooze$/i })).toBeDisabled()
    })
    await waitFor(() => expect(readRollPendingSelection(PENDING_USER_ID)).toBeNull())
  })
})
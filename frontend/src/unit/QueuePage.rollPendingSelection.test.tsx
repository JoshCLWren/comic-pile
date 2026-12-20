/**
 * #6494 — Queue reads the browser-owned Roll pending selection.
 *
 * The pending series the Queue renders from is the selection a Roll offer wrote
 * into partitioned local storage (#6493), not the Bootstrap pending pointer. A
 * Queue read/rating of that exact issue clears the same store, so the Roll page
 * stops offering it too.
 */
import { act, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import QueuePage from '../pages/QueuePage'
import { AuthContext } from '../contexts/AuthContext'
import type { AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import { SNOOZE_REQUIRES_PENDING_SERIES_REASON } from '../components/snoozeAvailability'
import {
  clearRollPendingSelectionForIssue,
  readRollPendingSelection,
  rollPendingSelectionStorageKey,
  writeRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'
import type { RollResponse } from '../types'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

const PENDING_USER_ID = 1
/** Exact owned issue the Roll offer selected, read/rated from the Queue. */
const ROLLED_ISSUE_ID = 700

class NoopIntersectionObserver {
  observe(): void {
    /* no-op */
  }
  unobserve(): void {
    /* no-op */
  }
  disconnect(): void {
    /* no-op */
  }
  takeRecords(): IntersectionObserverEntry[] {
    return []
  }
}

// SAFETY: the Queue only reads the signed-in user id from auth.
const AUTH_VALUE = cast<AuthContextValue>({
  authState: { status: 'authenticated', isLoading: false, user: { id: PENDING_USER_ID } },
  isAuthenticated: true,
  isLoading: false,
  user: { id: PENDING_USER_ID },
})

function servedThread(id: number, title: string, queuePosition: number, issuesRemaining: number) {
  return {
    id,
    title,
    status: 'active',
    queue_position: queuePosition,
    issues_remaining: issuesRemaining,
    total_issues: null,
    is_blocked: false,
    blocking_reasons: [],
  }
}

let transport: ReadingListTransport

function renderQueue() {
  return render(
    <BrowserRouter>
      <AuthContext.Provider value={AUTH_VALUE}>
        <ToastProvider>
          <BugReportRestoreProvider>
            <PositionMenuProvider>
              <QueuePage />
            </PositionMenuProvider>
          </BugReportRestoreProvider>
        </ToastProvider>
      </AuthContext.Provider>
    </BrowserRouter>,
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
  const triggers = await screen.findAllByRole('button', { name: /series actions/i })
  await user.click(triggers[rowIndex])
  return screen.getByRole('menuitem', { name: /^snooze$/i })
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  localStorage.clear()
  const servedThreads = [
    servedThread(1, 'Saga', 1, 5),
    servedThread(2, 'Descender', 2, 7),
  ]
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      if (collection === undefined || collection === 'queue') {
        return {
          data: {
            threads: servedThreads,
            next_page_token: null,
            total_count: servedThreads.length,
            active_count: servedThreads.length,
            filtered_count: servedThreads.length,
          },
        }
      }
      return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
    },
    'GET /api/v2/dependencies/blocked': () => ({ data: [] }),
    'POST /api/v2/threads:explainEligibility': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return {
        data: {
          threads: Object.fromEntries(body.thread_ids.map((id) => [
            id,
            { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] },
          ])),
        },
      }
    },
    'POST /api/v2/reading-boundaries': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return {
        data: {
          evaluator: 'enabled',
          threads: Object.fromEntries(body.thread_ids.map((id) => [
            id,
            { thread_id: id, state: 'available', summary: 'Available now', blockers: [] },
          ])),
        },
      }
    },
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.unstubAllGlobals()
  expect(unhandled).toEqual([])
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

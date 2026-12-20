import { act, render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import QueuePage from '../pages/QueuePage'
import { writeRollPendingSelection } from '../state/rollPendingSelection'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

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
  authState: { status: 'authenticated', isLoading: false, user: { id: 1 } },
  isAuthenticated: true,
  isLoading: false,
  user: { id: 1 },
})

let transport: ReadingListTransport

function renderQueue(): void {
  render(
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

function threadsRequests(): number {
  return transport.calls('GET /api/v2/threads').length
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  // The browser-owned Roll pending selection (#6493) starts empty; tests that
  // need a pending series seed it themselves (#6494).
  localStorage.clear()
  const servedThreads = [{
    id: 1,
    title: 'Saga',
    status: 'active',
    queue_position: 1,
    issues_remaining: 5,
  }]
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
    // The native reroll writer rejects the snooze: Roll unavailable.
    'POST /api/v2/roll/offer': () => ({ status: 500, data: { detail: 'Roll unavailable' } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.unstubAllGlobals()
  expect(unhandled).toEqual([])
})

it('does not refresh session or threads when native reroll snooze fails', async () => {
  // The browser-owned pending selection (#6493/#6494) is what makes this row's
  // Snooze available; Bootstrap no longer names the pending series.
  writeRollPendingSelection(1, { threadId: 1, title: 'Saga' })

  const user = userEvent.setup()
  renderQueue()

  await user.click(await screen.findByRole('button', { name: /series actions/i }))
  const threadsBefore = threadsRequests()
  await user.click(screen.getByRole('menuitem', { name: /^snooze$/i }))

  expect(await screen.findByText('Failed to snooze thread: Roll unavailable')).toBeInTheDocument()
  const offers = transport.calls('POST /api/v2/roll/offer')
  expect(offers).toHaveLength(1)
  expect(jsonBody<{ expected_pending_thread_id?: number }>(offers[0]!).expected_pending_thread_id).toBe(1)
  await act(async () => { await Promise.resolve() })
  expect(threadsRequests()).toBe(threadsBefore)
})

it('keeps snooze disabled before session data has loaded', async () => {
  const user = userEvent.setup()
  renderQueue()

  await user.click(await screen.findByRole('button', { name: /series actions/i }))
  const threadsBefore = threadsRequests()
  const snoozeMenuItem = screen.getByRole('menuitem', { name: /^snooze$/i })
  expect(snoozeMenuItem).toBeDisabled()
  await user.click(snoozeMenuItem)

  expect(transport.calls('POST /api/v2/roll/offer')).toEqual([])
  expect(threadsRequests()).toBe(threadsBefore)
  expect(screen.queryByText(/Failed to snooze/)).not.toBeInTheDocument()
})

import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import userEvent from '@testing-library/user-event'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import QueuePage from '../pages/QueuePage'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { ThreadListItem } from '../types'

/**
 * #7620: the finished shelf is a bounded read of its own rendered below the
 * active list (collapsed). While the active Queue still has a continuation
 * cursor it stays unread. The removed shelf also stays unread on open (#7620)
 * and loads once when the reader taps the Queue header Removed (n) button (#7726).
 * The count comes from the active Queue response, not a second read.
 */
class NoopIntersectionObserver {
  observe(): void {
    /* no-op: the sentinel stays offscreen for this test */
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

let transport: ReadingListTransport
let pageHoldsNextPage = true
let servedRemoved: ThreadListItem[] = []
let servedExcludedCount = 0

function sagaThread() {
  return {
    id: 1,
    title: 'Saga',
    status: 'active',
    queue_position: 1,
    issues_remaining: 5,
  }
}

function renderQueue() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <BrowserRouter>
      <ToastProvider>
        <BugReportRestoreProvider>
          <PositionMenuProvider>
            <QueuePage />
          </PositionMenuProvider>
        </BugReportRestoreProvider>
      </ToastProvider>
    </BrowserRouter>,
    {
      wrapper: ({ children }: PropsWithChildren) => (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      ),
    },
  )
}

function collectionCalls(collection: 'completed' | 'excluded') {
  return transport.ledger.requests().filter(
    (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.collection?.[0] === collection,
  )
}

function queueCalls() {
  return transport.ledger.requests().filter(
    (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.collection?.[0] === undefined,
  )
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  pageHoldsNextPage = true
  servedRemoved = []
  servedExcludedCount = 0
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      if (collection === undefined || collection === 'queue') {
        return {
          data: {
            threads: [sagaThread()],
            // More active series remain, so the shelves are not needed yet.
            next_page_token: pageHoldsNextPage ? 'next-page' : null,
            total_count: 2,
            active_count: 2,
            filtered_count: 2,
            excluded_count: servedExcludedCount,
          },
        }
      }
      if (collection === 'excluded') {
        return {
          data: {
            threads: servedRemoved,
            next_page_token: null,
            total_count: servedRemoved.length,
            active_count: 0,
            filtered_count: servedRemoved.length,
          },
        }
      }
      return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
    },
    'POST /api/v2/queue-exclusions/restore': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return { data: { restored_thread_ids: body.thread_ids } }
    },
    'GET /api/v2/dependencies/blocked': () => ({ data: [] }),
    'POST /api/v2/threads:explainEligibility': () => ({ data: { threads: {} } }),
    'POST /api/v2/reading-boundaries': () => ({ data: { threads: {}, evaluator: 'unavailable' } }),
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

it('defers the finished and removed shelves while the active queue has another page, then reads removed once on tap', async () => {
  servedExcludedCount = 1
  const user = userEvent.setup()
  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()
  await waitFor(() => expect(transport.ledger.requests().some((r) => r.path === '/api/v2/threads')).toBe(true))
  expect(collectionCalls('completed')).toHaveLength(0)
  expect(collectionCalls('excluded')).toHaveLength(0)

  await user.click(screen.getByRole('button', { name: 'More' }))
  await user.click(screen.getByRole('menuitem', { name: /Removed \(1\)/ }))
  await waitFor(() => expect(collectionCalls('excluded')).toHaveLength(1))
})

it('hides the Removed entry at 0 without reading the removed shelf', async () => {
  const user = userEvent.setup()
  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()
  await waitFor(() => expect(transport.ledger.requests().some((r) => r.path === '/api/v2/threads')).toBe(true))
  await user.click(screen.getByRole('button', { name: 'More' }))
  expect(screen.queryByRole('menuitem', { name: /Removed/ })).not.toBeInTheDocument()
  expect(collectionCalls('excluded')).toHaveLength(0)
})

it('reads one active page on open and loads each shelf only after the cursor is exhausted', async () => {
  // A single bounded page exhausts the active cursor. The first list read is
  // still only the active Queue; the finished and removed shelves follow it,
  // once each, never as a parallel three-read burst on open (#7620).
  pageHoldsNextPage = false
  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()
  await waitFor(() => expect(collectionCalls('completed')).toHaveLength(1))
  await waitFor(() => expect(collectionCalls('excluded')).toHaveLength(1))
  expect(queueCalls()).toHaveLength(1)
  expect(collectionCalls('completed')).toHaveLength(1)
  expect(collectionCalls('excluded')).toHaveLength(1)

  const requests = transport.ledger.requests()
  const firstThreadRead = (collection: 'completed' | 'excluded' | undefined) =>
    requests.findIndex(
      (r) =>
        r.method === 'GET' &&
        r.path === '/api/v2/threads' &&
        r.query.collection?.[0] === collection,
    )
  const activeIndex = firstThreadRead(undefined)
  expect(activeIndex).toBeGreaterThanOrEqual(0)
  expect(firstThreadRead('completed')).toBeGreaterThan(activeIndex)
  expect(firstThreadRead('excluded')).toBeGreaterThan(activeIndex)
})

it('reads each shelf once when a search needs their rows', async () => {
  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()
  fireEvent.change(screen.getByRole('textbox', { name: 'Search series' }), {
    target: { value: 'Saga' },
  })

  await waitFor(() => expect(collectionCalls('completed')).toHaveLength(1))
  expect(collectionCalls('excluded')).toHaveLength(1)
})

it('shows the Removed count from the active response and restores in one tap with a toast (#7726)', async () => {
  servedExcludedCount = 1
  servedRemoved = [
    {
      id: 9, title: 'East of West', status: 'excluded', queue_position: 0, issues_remaining: 4,
      total_issues: null, is_blocked: false, blocking_reasons: [],
      created_at: '2024-01-01T00:00:00Z', last_activity_at: null,
      manual_creator_credits: [], tags: [],
    },
  ]
  const user = userEvent.setup()
  renderQueue()

  await user.click(await screen.findByRole('button', { name: 'More' }))
  const removedJump = await screen.findByRole('menuitem', { name: 'Removed (1)' })
  expect(collectionCalls('excluded')).toHaveLength(0)
  await user.click(removedJump)
  expect(await screen.findByRole('button', { name: 'Restore East of West to My Comics' })).toBeVisible()
  await user.click(screen.getByRole('button', { name: 'Restore East of West to My Comics' }))

  await waitFor(() => expect(transport.calls('POST /api/v2/queue-exclusions/restore')).toHaveLength(1))
  expect(jsonBody<{ thread_ids: number[] }>(transport.calls('POST /api/v2/queue-exclusions/restore')[0]!)).toEqual({
    thread_ids: [9],
  })
  expect(await screen.findByTestId('toast-notification')).toHaveTextContent(
    'Restored "East of West" at the top of My Comics.',
  )
})

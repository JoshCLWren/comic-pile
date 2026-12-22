import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import QueuePage from '../pages/QueuePage'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

/**
 * #7620: the finished and removed shelves are bounded reads of their own, but
 * they render below the active list (collapsed). While the active Queue still
 * has a continuation cursor they must stay unread, so opening the Library sends
 * exactly one `/threads` request instead of three in parallel.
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

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      if (collection === undefined || collection === 'queue') {
        return {
          data: {
            threads: [sagaThread()],
            // More active series remain, so the shelves are not needed yet.
            next_page_token: 'next-page',
            total_count: 2,
            active_count: 2,
            filtered_count: 2,
          },
        }
      }
      return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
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

it('defers the finished and removed shelves while the active queue has another page', async () => {
  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()
  await waitFor(() => expect(transport.ledger.requests().some((r) => r.path === '/api/v2/threads')).toBe(true))
  expect(collectionCalls('completed')).toHaveLength(0)
  expect(collectionCalls('excluded')).toHaveLength(0)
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

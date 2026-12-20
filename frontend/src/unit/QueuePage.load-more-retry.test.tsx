import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import QueuePage from '../pages/QueuePage'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

class EagerIntersectionObserver {
  root: Document | Element | null = null

  rootMargin = ''

  thresholds: number[] = []

  scrollMargin = ''

  constructor(private callback: IntersectionObserverCallback) {}
  observe(target: Element): void {
    queueMicrotask(() => {
      if (typeof document !== 'undefined') {
        // SAFETY: the sentinel hook reads only isIntersecting/target from entries
        this.callback([{ isIntersecting: true, target } as IntersectionObserverEntry], this)
      }
    })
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
let nextPageResponses: LedgerResponse[]
let servedNextPageToken: string | null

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

function queuePageCalls() {
  return transport.ledger.requests().filter(
    (r) => r.path === '/api/v2/threads' && (r.query.collection?.[0] === undefined || r.query.collection?.[0] === 'queue'),
  )
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', EagerIntersectionObserver)
  nextPageResponses = []
  servedNextPageToken = 'page-2'
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      if (collection === undefined || collection === 'queue') {
        if (request.query.page_token?.[0]) {
          return nextPageResponses.length > 0
            ? nextPageResponses.shift()!
            : {
                data: {
                  threads: [{ ...sagaThread(), id: 2, title: 'Spawn', queue_position: 2 }],
                  next_page_token: null,
                  total_count: 2,
                  active_count: 2,
                  filtered_count: 2,
                },
              }
        }
        return {
          data: {
            threads: [sagaThread()],
            next_page_token: servedNextPageToken,
            total_count: servedNextPageToken ? 2 : 1,
            active_count: servedNextPageToken ? 2 : 1,
            filtered_count: servedNextPageToken ? 2 : 1,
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

it('offers a retry affordance when the next-page fetch fails', async () => {
  nextPageResponses.push({ status: 500, data: { detail: 'down' } })
  const user = userEvent.setup()
  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()

  const retry = await screen.findByTestId('queue-load-more-retry')
  expect(retry).toBeInTheDocument()

  await user.click(retry)

  await waitFor(() => {
    expect(queuePageCalls().filter((r) => r.query.page_token?.[0] === 'page-2')).toHaveLength(2)
  })
})

it('does not offer a retry affordance when there is no further page', async () => {
  servedNextPageToken = null
  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()
  expect(screen.queryByTestId('queue-load-more-retry')).not.toBeInTheDocument()
})

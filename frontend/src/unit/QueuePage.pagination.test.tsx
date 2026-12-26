import { render, screen, waitFor } from '../test/renderWithQueryClient'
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
let firstPageHeld: boolean
let firstPageFails: boolean
let nextPageResponses: Array<LedgerResponse | Promise<LedgerResponse>>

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

function nextPageCalls() {
  return transport.ledger.requests().filter(
    (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.page_token?.[0] === 'next-page',
  )
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', EagerIntersectionObserver)
  firstPageHeld = false
  firstPageFails = false
  nextPageResponses = []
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
        if (firstPageHeld) return new Promise(() => {})
        if (firstPageFails) return { status: 500, data: { detail: 'queue unavailable' } }
        return {
          data: {
            threads: [sagaThread()],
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

it('shows the initial full-screen loader before any queue data exists', async () => {
  firstPageHeld = true

  renderQueue()

  await waitFor(() => expect(screen.queryByRole('list', { name: 'Series in My Comics' })).not.toBeInTheDocument())
  expect(screen.queryByText('Saga')).not.toBeInTheDocument()
  expect(screen.queryByRole('heading', { name: 'My Comics' })).not.toBeInTheDocument()
})

it('keeps loaded rows visible and shows loading indicator while another page is loading', async () => {
  nextPageResponses.push(new Promise(() => {}))

  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()
  expect(await screen.findByTestId('queue-loading-more')).toBeInTheDocument()
  await waitFor(() => expect(nextPageCalls().length).toBeGreaterThan(0))
  expect(screen.getByText('Saga')).toBeInTheDocument()
})

it('loads the next page via infinite scroll and absorbs request rejection', async () => {
  nextPageResponses.push({ status: 500, data: { detail: 'next page unavailable' } })

  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()
  expect(await screen.findByTestId('queue-infinite-scroll-sentinel')).toBeInTheDocument()
  await waitFor(() => expect(nextPageCalls().length).toBeGreaterThan(0))
  // The rejected page is absorbed: loaded rows survive the failure.
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
})

it('shows an incremental-load error without discarding the loaded queue', async () => {
  nextPageResponses.push({ status: 500, data: { detail: 'next page unavailable' } })

  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()
  const alert = await screen.findByRole('alert')
  expect(alert).toHaveTextContent("Couldn't load the next batch of series.Try again")
})

it('mark-read-then-paginate: restarts the queue when the next-page cursor is stale', async () => {
  // The queue reordered after a read/rating commit, so the cursor page 2 was
  // requested with is no longer accepted by the list endpoint.
  nextPageResponses.push({
    status: 400,
    data: { detail: 'Queue page token does not match current search, sort or browse filter' },
  })

  renderQueue()

  expect(await screen.findByText('Saga')).toBeInTheDocument()
  await waitFor(() => expect(nextPageCalls().length).toBeGreaterThan(0))

  // The loader drops its pages, re-requests the first page and continues...
  await waitFor(() => {
    const firstPageCalls = transport.ledger.requests().filter(
      (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.page_token?.[0] === undefined,
    )
    expect(firstPageCalls.length).toBeGreaterThanOrEqual(2)
  })
  expect(await screen.findByText('Spawn')).toBeInTheDocument()
  // ...and the dead cursor never becomes a reader-facing error banner.
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()
})

it('does not show an incremental error before the queue has produced a data snapshot', async () => {
  firstPageFails = true

  renderQueue()

  expect(await screen.findByText('Series count unavailable.')).toBeInTheDocument()
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  expect(screen.queryByText('Saga')).not.toBeInTheDocument()
})

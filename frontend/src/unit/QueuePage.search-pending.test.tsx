import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import QueuePage from '../pages/QueuePage'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let queueHeld = false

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

const queueThread = (id: number, title: string, position: number) => ({
  id,
  title,
  status: 'active',
  queue_position: position,
  issues_remaining: 5,
  total_issues: null,
  is_blocked: false,
  blocking_reasons: [],
  created_at: '2024-01-01T00:00:00Z',
  last_activity_at: null,
  manual_creator_credits: [],
  tags: [],
})

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  queueHeld = false
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      if (collection === undefined || collection === 'queue') {
        if (queueHeld) return new Promise(() => undefined)
        return {
          data: {
            threads: [queueThread(1, 'Saga', 1), queueThread(2, 'Spawn', 2)],
            next_page_token: null,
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
  expect(unhandled).toEqual([])
})

function queueCalls() {
  return transport.ledger.requests().filter(
    (r) => r.path === '/api/v2/threads' && (r.query.collection?.[0] === undefined || r.query.collection?.[0] === 'queue'),
  )
}

describe('Queue search-key transition loading treatment', () => {
  it('keeps controls rendered (no full-page loader) when a search commit is pending with previous data', async () => {
    renderQueue()
    expect(await screen.findByText('Saga')).toBeInTheDocument()

    queueHeld = true
    const user = userEvent.setup()
    await user.type(screen.getByLabelText('Search series'), 'a{Enter}')
    await waitFor(() => expect(queueCalls().length).toBeGreaterThanOrEqual(2))

    // The full-page loader (`.h-screen` container) must NOT replace the Queue
    // page: controls survive the pending search transition with an inline
    // loading treatment instead of the destructive full-screen path.
    expect(document.querySelector('.h-screen')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'More' })).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'My Comics' })).toBeInTheDocument()
    expect(screen.getByTestId('queue-search-loading')).toBeInTheDocument()
    expect(screen.queryByText('Saga')).not.toBeInTheDocument()
    expect(screen.queryByText('Spawn')).not.toBeInTheDocument()
  })

  it('still renders the full-page loader only when there is no data at all', async () => {
    queueHeld = true
    renderQueue()
    await waitFor(() => expect(queueCalls()).not.toEqual([]))

    expect(document.querySelector('.h-screen')).toBeInTheDocument()
    expect(screen.getByRole('status')).toBeInTheDocument()
    expect(screen.queryByRole('list', { name: 'Series in My Comics' })).not.toBeInTheDocument()
  })
})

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

let transport: ReadingListTransport

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      if (collection === undefined || collection === 'queue') {
        const search = request.query.search?.[0]?.toLowerCase() ?? ''
        const all = [queueThread(1, 'Saga', 1), queueThread(2, 'Spawn', 2), queueThread(3, 'Sandman', 3)]
        const threads = search ? all.filter((thread) => thread.title.toLowerCase().includes(search)) : all
        return {
          data: {
            threads,
            next_page_token: null,
            total_count: all.length,
            active_count: all.length,
            filtered_count: threads.length,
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

function queueListCalls() {
  return transport.ledger.requests().filter(
    (r) => r.path === '/api/v2/threads' && (r.query.collection?.[0] === undefined || r.query.collection?.[0] === 'queue'),
  )
}

describe('Queue search filters as you type (#7728)', () => {
  it('updates the list after three typed characters without Enter and sends one debounced request', async () => {
    const user = userEvent.setup()
    renderQueue()
    expect(await screen.findByText('Saga')).toBeInTheDocument()
    const before = queueListCalls().length

    await user.type(screen.getByLabelText('Search series'), 'Sag')

    await waitFor(
      () => {
        expect(screen.getAllByText('Saga').length).toBeGreaterThan(0)
        expect(screen.queryByText('Spawn')).not.toBeInTheDocument()
        expect(screen.getByTestId('queue-result-count')).toHaveTextContent('1 of 3 series')
      },
      { timeout: 3000 },
    )

    const searchCalls = queueListCalls()
      .slice(before)
      .filter((r) => r.query.search?.[0] !== undefined)
    await waitFor(() => expect(searchCalls).toHaveLength(1))
    expect(searchCalls[0]?.query.search?.[0]).toBe('Sag')
  })
})

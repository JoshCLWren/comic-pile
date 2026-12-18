import { render, screen, waitFor } from '@testing-library/react'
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
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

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
  const ui = (
    <BrowserRouter>
      <ToastProvider>
        <BugReportRestoreProvider>
          <PositionMenuProvider>
            <QueuePage />
          </PositionMenuProvider>
        </BugReportRestoreProvider>
      </ToastProvider>
    </BrowserRouter>
  )
  return render(ui, {
    wrapper: ({ children }: PropsWithChildren) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    ),
  })
}

const queueThread = (id: number, title: string, position: number) => ({
  id,
  title,
  status: 'active',
  queue_position: position,
  issues_remaining: 5,
  total_issues: null,
  is_blocked: false,
  blocking_reasons: [] as string[],
  created_at: '2024-01-01T00:00:00Z',
  last_activity_at: null,
  manual_creator_credits: [],
  tags: [],
})

let transport: ReadingListTransport
let servedCounts = { active: 5, filtered: 2 }
let queueMode: 'data' | 'held' | 'error' = 'data'

function queuePagePayload() {
  return {
    threads: [queueThread(1, 'Saga', 1), queueThread(2, 'Spawn', 2)],
    next_page_token: null,
    total_count: servedCounts.active,
    active_count: servedCounts.active,
    filtered_count: servedCounts.filtered,
  }
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  servedCounts = { active: 5, filtered: 2 }
  queueMode = 'data'
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      if (collection === undefined || collection === 'queue') {
        if (queueMode === 'held') return new Promise(() => undefined)
        if (queueMode === 'error') return { status: 500, data: { detail: 'down' } }
        return { data: queuePagePayload() }
      }
      return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
    },
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
    'GET /api/v2/dependencies/blocked': () => ({ data: [] }),
    'POST /api/v2/threads:explainEligibility': () => ({ data: { threads: {} } }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'POST /api/v2/reading-boundaries': () => ({ data: { threads: {}, evaluator: 'unavailable' } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('Queue search result count display (#3614)', () => {
  it('renders the settled N of M count next to the search controls', async () => {
    servedCounts = { active: 5, filtered: 2 }
    renderQueue()

    expect(await screen.findByTestId('queue-result-count')).toHaveTextContent('2 of 5 series')
  })

  it('renders updating and unavailable states without inventing totals', async () => {
    const user = userEvent.setup()
    const { unmount } = renderQueue()
    expect(await screen.findByTestId('queue-result-count')).toHaveTextContent('2 of 5 series')

    queueMode = 'held'
    await user.type(screen.getByLabelText('Search series'), 'x{Enter}')
    await waitFor(
      () => expect(screen.getByTestId('queue-result-count')).toHaveTextContent('Updating series count…'),
      { timeout: 3000 },
    )
    unmount()

    queueMode = 'error'
    renderQueue()
    expect(await screen.findByTestId('queue-result-count')).toHaveTextContent('Series count unavailable.')
  })

  it('exposes the count as a polite live status for assistive tech', async () => {
    servedCounts = { active: 5, filtered: 5 }
    renderQueue()

    const count = await screen.findByTestId('queue-result-count')
    expect(count).toHaveAttribute('role', 'status')
    expect(count).toHaveAttribute('aria-live', 'polite')
    expect(count).toHaveClass('min-h-4', 'text-xs')
  })
})

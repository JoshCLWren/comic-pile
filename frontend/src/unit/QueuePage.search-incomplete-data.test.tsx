import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import userEvent from '@testing-library/user-event'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import QueuePage from '../pages/QueuePage'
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

const PREVIOUS_ROWS = [
  { id: 1, title: 'Saga', status: 'active', queue_position: 1, issues_remaining: 5 },
  { id: 2, title: 'Spawn', status: 'active', queue_position: 2, issues_remaining: 5 },
]

type SearchMode = 'pending' | 'empty' | 'filter'

let transport: ReadingListTransport
let searchMode: SearchMode

function searchRequests() {
  return transport.ledger.requests().filter(
    (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.search?.[0],
  )
}

function renderQueue(): void {
  render(
    <BrowserRouter>
      <ToastProvider>
        <BugReportRestoreProvider>
          <PositionMenuProvider>
            <QueuePage />
          </PositionMenuProvider>
        </BugReportRestoreProvider>
      </ToastProvider>
    </BrowserRouter>,
  )
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  searchMode = 'filter'
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      if (collection && collection !== 'queue') {
        return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
      }
      const term = request.query.search?.[0]
      if (searchMode === 'empty') {
        return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
      }
      if (term && searchMode === 'pending') {
        // Hold the applied search in flight: the page must show its loading
        // state, never the previous key's rows or an empty-search verdict.
        return new Promise(() => {})
      }
      if (term && searchMode === 'filter') {
        const rows = PREVIOUS_ROWS.filter((t) => t.title.toLowerCase().includes(term.toLowerCase()))
        return {
          data: { threads: rows, next_page_token: null, total_count: 2, active_count: 2, filtered_count: rows.length },
        }
      }
      if (searchMode === 'pending') {
        return {
          data: {
            threads: PREVIOUS_ROWS,
            next_page_token: 'next-page-token',
            total_count: 10,
            active_count: 10,
            filtered_count: 10,
          },
        }
      }
      return {
        data: { threads: PREVIOUS_ROWS, next_page_token: null, total_count: 2, active_count: 2, filtered_count: 2 },
      }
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

describe('Queue search with incomplete data', () => {
  it('shows loading instead of previous-key rows while a non-empty Queue search is pending', async () => {
    searchMode = 'pending'
    const user = userEvent.setup()

    renderQueue()

    const searchInput = await screen.findByPlaceholderText('Search...')
    await user.type(searchInput, 'NonExistent')

    await waitFor(() => {
      expect(searchRequests().some((r) => r.query.search?.[0] === 'NonExistent')).toBe(true)
      expect(screen.getByText('Loading series...')).toBeInTheDocument()
      expect(screen.queryByText(/No active series match your search/)).not.toBeInTheDocument()
      expect(screen.queryByText('Saga')).not.toBeInTheDocument()
      expect(screen.queryByText('Spawn')).not.toBeInTheDocument()
    }, { timeout: 4000 })
  })

  it('shows "No active series match your search" when searching and there are no matching threads at all', async () => {
    searchMode = 'empty'
    const user = userEvent.setup()

    renderQueue()

    // Trigger a search to enter the searching state
    const searchInput = await screen.findByPlaceholderText('Search...')
    await user.type(searchInput, 'Saga')

    // Wait for the debounce delay to ensure the search state is properly entered
    await waitFor(() => {
      expect(screen.getByText(/No active series match your search/)).toBeInTheDocument()
      expect(screen.queryByText('Loading series...')).not.toBeInTheDocument()
    }, { timeout: 4000 })
  })

  it('renders only the server rows returned for the applied search', async () => {
    searchMode = 'filter'
    const user = userEvent.setup()

    renderQueue()

    const searchInput = await screen.findByPlaceholderText('Search...')
    await user.type(searchInput, 'Saga')

    await waitFor(() => {
      expect(searchRequests().some((r) => r.query.search?.[0] === 'Saga')).toBe(true)
      expect(screen.getByText('Saga')).toBeInTheDocument()
      expect(screen.queryByText('Loading series...')).not.toBeInTheDocument()
      expect(screen.queryByText(/No active series match your search/)).not.toBeInTheDocument()
      // Verify that Spawn is filtered out
      expect(screen.queryByText('Spawn')).not.toBeInTheDocument()
    }, { timeout: 4000 })
  })
})

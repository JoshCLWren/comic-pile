import { act, fireEvent, render, screen } from '../test/renderWithQueryClient'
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
  vi.useRealTimers()
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

function queueListCalls() {
  return transport.ledger.requests().filter(
    (r) => r.path === '/api/v2/threads' && (r.query.collection?.[0] === undefined || r.query.collection?.[0] === 'queue'),
  )
}

async function flushWithClock(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

describe('Queue search filters as you type (#7728)', () => {
  it('updates the list after three typed characters without Enter and sends one debounced request on a controlled clock', async () => {
    vi.useFakeTimers()
    renderQueue()
    for (let i = 0; i < 10 && !screen.queryByText('Saga'); i += 1) {
      await flushWithClock()
    }
    expect(screen.getByText('Saga')).toBeInTheDocument()
    const before = queueListCalls().length

    const input = screen.getByLabelText('Search series')
    fireEvent.change(input, { target: { value: 'S' } })
    await flushWithClock(100)
    fireEvent.change(input, { target: { value: 'Sa' } })
    await flushWithClock(100)
    fireEvent.change(input, { target: { value: 'Sag' } })

    // Nothing is sent per keystroke: the debounce has not elapsed yet.
    await flushWithClock(399)
    expect(queueListCalls().length).toBe(before)
    expect(screen.getByText('Spawn')).toBeInTheDocument()

    // The single debounced request fires at 400 ms and updates the list.
    await flushWithClock(1)
    for (let i = 0; i < 20 && screen.queryByTestId('queue-result-count')?.textContent !== '1 of 3 series'; i += 1) {
      await flushWithClock()
    }
    expect(screen.queryByText('Spawn')).not.toBeInTheDocument()
    expect(screen.getByText('Saga')).toBeInTheDocument()
    expect(screen.getByTestId('queue-result-count')).toHaveTextContent('1 of 3 series')

    const searchCalls = queueListCalls()
      .slice(before)
      .filter((r) => r.query.search?.[0] !== undefined)
    expect(searchCalls).toHaveLength(1)
    expect(searchCalls[0]?.query.search?.[0]).toBe('Sag')

    // No later trailing request arrives from the debounce.
    await flushWithClock(1000)
    expect(queueListCalls().slice(before).filter((r) => r.query.search?.[0] !== undefined)).toHaveLength(1)
  })

  it('keeps the typed space and ignores a late answer for a two-word search (#8100)', async () => {
    vi.useFakeTimers()
    let resolveFirst!: (value: { data: unknown }) => void
    const firstResponse = new Promise<{ data: unknown }>((resolve) => {
      resolveFirst = resolve
    })
    transport.handlers['GET /api/v2/threads'] = (request) => {
      const collection = request.query.collection?.[0]
      if (collection === undefined || collection === 'queue') {
        const search = request.query.search?.[0]?.toLowerCase() ?? ''
        if (search === 'astro') return firstResponse
        const all = [queueThread(4, 'Astro City', 1), queueThread(1, 'Saga', 2), queueThread(2, 'Spawn', 3)]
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
    }

    renderQueue()
    for (let i = 0; i < 10 && !screen.queryByText('Saga'); i += 1) {
      await flushWithClock()
    }
    expect(screen.getByText('Saga')).toBeInTheDocument()

    const input = screen.getByLabelText('Search series')
    fireEvent.change(input, { target: { value: 'Astro' } })
    // The debounce fires while the reader taps the space bar for the next word.
    act(() => {
      vi.advanceTimersByTime(400)
      fireEvent.change(input, { target: { value: 'Astro ' } })
    })
    expect(input).toHaveValue('Astro ')
    await flushWithClock(0)
    expect(queueListCalls().some((r) => r.query.search?.[0] === 'Astro')).toBe(true)

    // Type the second word while the first request is still in flight.
    fireEvent.change(input, { target: { value: 'Astro C' } })
    fireEvent.change(input, { target: { value: 'Astro City' } })
    expect(input).toHaveValue('Astro City')

    await flushWithClock(400)
    for (let i = 0; i < 20 && !screen.queryByText('Astro City'); i += 1) {
      await flushWithClock()
    }
    expect(input).toHaveValue('Astro City')
    expect(screen.getByText('Astro City')).toBeInTheDocument()
    expect(screen.getByTestId('queue-result-count')).toHaveTextContent('1 of 3 series')

    // The older search answer arrives late and must not replace the current results.
    await act(async () => {
      resolveFirst({
        data: {
          threads: [queueThread(9, 'Astro Boy', 9)],
          next_page_token: null,
          total_count: 1,
          active_count: 1,
          filtered_count: 1,
        },
      })
      await Promise.resolve()
    })
    await flushWithClock(0)
    expect(input).toHaveValue('Astro City')
    expect(screen.getByText('Astro City')).toBeInTheDocument()
    expect(screen.queryByText('Astro Boy')).not.toBeInTheDocument()
  })
})

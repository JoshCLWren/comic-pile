import { act, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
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

function activeThread(id: number, title: string) {
  return {
    id,
    title,
    status: 'active',
    queue_position: id,
    issues_remaining: 5,
  }
}

let transport: ReadingListTransport
let servedThreads: Array<ReturnType<typeof activeThread> & { status?: string }>

function renderQueue(): void {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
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
    {
      wrapper: ({ children }: PropsWithChildren) => (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      ),
    },
  )
}

function legacyGroupRequests() {
  return transport.ledger.requests().filter(({ path }) => /\/v2\/(?:readingOrderGroups|reading-order-groups)(?:[/:?]|$)/.test(path))
}

async function settleQueueRequests() {
  await act(async () => { await Promise.resolve() })
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  servedThreads = []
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
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('QueuePage retired crossover network requests', () => {
  it('never requests retired crossover memberships for active queue rows', async () => {
    servedThreads = [
      activeThread(1, 'Saga'),
      activeThread(2, 'Spawn'),
      activeThread(3, 'Invincible'),
      activeThread(4, 'Watchmen'),
      activeThread(5, 'Saga II'),
    ]

    renderQueue()

    await waitFor(() => expect(screen.getByRole('list', { name: 'Series in My Comics' })).toBeInTheDocument())
    await waitFor(() => expect(transport.calls('POST /api/v2/reading-boundaries')).not.toEqual([]))
    await settleQueueRequests()
    expect(legacyGroupRequests()).toHaveLength(0)
  })

  it('does not request legacy memberships for completed or active rows', async () => {
    servedThreads = [
      activeThread(1, 'Saga'),
      { ...activeThread(99, 'Finished Series'), status: 'completed' },
    ]

    renderQueue()

    await waitFor(() => expect(screen.getByRole('list', { name: 'Series in My Comics' })).toBeInTheDocument())
    await waitFor(() => expect(transport.calls('POST /api/v2/reading-boundaries')).not.toEqual([]))
    await settleQueueRequests()
    expect(legacyGroupRequests()).toHaveLength(0)
  })

  it('does not surface stale group memberships', async () => {
    servedThreads = [activeThread(1, 'Saga'), activeThread(2, 'Spawn')]

    renderQueue()

    await waitFor(() => expect(screen.getByRole('list', { name: 'Series in My Comics' })).toBeInTheDocument())
    await waitFor(() => expect(transport.calls('POST /api/v2/reading-boundaries')).not.toEqual([]))
    expect(screen.queryByRole('link', { name: 'Rotworld' })).not.toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Night of the Owls' })).not.toBeInTheDocument()
    await settleQueueRequests()
    expect(legacyGroupRequests()).toHaveLength(0)
  })

  it('does not issue a crossover request for an empty queue', async () => {
    servedThreads = []

    renderQueue()

    expect(await screen.findByTestId('queue-empty')).toBeInTheDocument()
    await settleQueueRequests()
    expect(legacyGroupRequests()).toHaveLength(0)
  })
})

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

function queueThread(id: number, title: string, position: number) {
  return {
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
  }
}

let transport: ReadingListTransport
let servedThreads: Array<ReturnType<typeof queueThread>>
let servedCounts = { active: 2, filtered: 2 }
let shuffleQueue: Array<LedgerResponse | Promise<LedgerResponse>>

function shuffleCalls() {
  return transport.calls('POST /api/v2/queue-orders')
}

function heldLedger<T>() {
  let resolveFn!: (value: { data: T }) => void
  const promise = new Promise<LedgerResponse>((resolve) => { resolveFn = resolve })
  return { promise, resolve: (data: T) => resolveFn({ data }) }
}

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

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  servedThreads = [queueThread(1, 'Saga', 1), queueThread(2, 'Spawn', 2)]
  servedCounts = { active: 2, filtered: 2 }
  shuffleQueue = []
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      if (collection === undefined || collection === 'queue') {
        return {
          data: {
            threads: servedThreads,
            next_page_token: null,
            total_count: servedCounts.active,
            active_count: servedCounts.active,
            filtered_count: servedCounts.filtered,
          },
        }
      }
      return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
    },
    'GET /api/v2/dependencies/blocked': () => ({ data: [] }),
    'POST /api/v2/threads:explainEligibility': () => ({ data: { threads: {} } }),
    'POST /api/v2/reading-boundaries': () => ({ data: { threads: {}, evaluator: 'unavailable' } }),
    'POST /api/v2/queue-orders': () =>
      (shuffleQueue.length > 0 ? shuffleQueue.shift()! : { data: {} }),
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

/** Opens the Queue More menu and returns its Shuffle entry. */
async function openShuffle(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole('button', { name: 'More' }))
  return screen.findByRole('menuitem', { name: 'Shuffle' })
}

describe('Queue shuffle availability', () => {
  it('disables shuffle when fewer than two active threads are available', async () => {
    const user = userEvent.setup()
    servedThreads = [queueThread(1, 'Saga', 1)]
    servedCounts = { active: 1, filtered: 1 }

    renderQueue()

    expect(await openShuffle(user)).toHaveAttribute('aria-disabled', 'true')
  })

  it('keeps shuffle disabled while a shuffle mutation is pending', async () => {
    const heldShuffle = heldLedger<unknown>()
    shuffleQueue.push(heldShuffle.promise)
    const user = userEvent.setup()

    renderQueue()
    await user.click(await openShuffle(user))
    await user.click(await screen.findByTestId('confirm-shuffle-queue'))

    expect(await openShuffle(user)).toHaveAttribute('aria-disabled', 'true')
  })

  it('enables shuffle when at least two active threads are available and no shuffle is pending', async () => {
    const user = userEvent.setup()
    renderQueue()

    expect(await openShuffle(user)).not.toHaveAttribute('aria-disabled', 'true')
  })

  it('enables shuffle from the authoritative count even when only one thread is loaded', async () => {
    const user = userEvent.setup()
    servedThreads = [queueThread(1, 'Saga', 1)]
    servedCounts = { active: 120, filtered: 1 }

    renderQueue()

    expect(await openShuffle(user)).not.toHaveAttribute('aria-disabled', 'true')
  })
})

/**
 * Issue #3109: SHUFFLE reorders the entire queue in one click, so it must be
 * confirmed before the mutation runs and cancelling must leave the queue
 * untouched.
 */
describe('Queue shuffle confirmation', () => {
  function renderShuffleableQueue() {
    renderQueue()
  }

  it('warns about the affected series count instead of shuffling on the first click', async () => {
    const user = userEvent.setup()
    renderShuffleableQueue()

    expect(screen.queryByRole('heading', { name: 'Shuffle My Comics' })).not.toBeInTheDocument()

    await user.click(await openShuffle(user))

    expect(await screen.findByRole('heading', { name: 'Shuffle My Comics' })).toBeInTheDocument()
    expect(screen.getByTestId('shuffle-queue-dialog')).toHaveTextContent(/reorders all 2 series/i)
    expect(shuffleCalls()).toEqual([])
  })

  it('leaves the queue untouched when the confirmation is cancelled', async () => {
    const user = userEvent.setup()
    renderShuffleableQueue()

    await user.click(await openShuffle(user))
    await user.click(screen.getByRole('button', { name: 'Cancel' }))

    await waitFor(() =>
      expect(screen.queryByRole('heading', { name: 'Shuffle My Comics' })).not.toBeInTheDocument(),
    )
    expect(shuffleCalls()).toEqual([])
  })

  it('shuffles and closes the confirmation once the reader confirms', async () => {
    const user = userEvent.setup()
    renderShuffleableQueue()

    await user.click(await openShuffle(user))
    await user.click(await screen.findByTestId('confirm-shuffle-queue'))

    await waitFor(() => expect(shuffleCalls()).toHaveLength(1))
    await waitFor(() =>
      expect(screen.queryByRole('heading', { name: 'Shuffle My Comics' })).not.toBeInTheDocument(),
    )
  })
})

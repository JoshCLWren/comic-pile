import { QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactElement, ReactNode } from 'react'
import { act, render, screen, waitFor } from '../test/renderWithQueryClient'
import { queryKeys } from '../query/queryKeys'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import { affinityInsufficientHistory } from './affinityFixtures'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import { ComicIdentity } from '../pages/RollPage/components/ComicIdentity'
import { creatorsApi } from '../services/creatorsApi'
import { queryClient } from '../query/queryClient'
import { summariesResponse } from './creatorRollAnalyticsFixtures'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'

const toast = createToastSpy()

function ToastWrapper({ children }: { children: ReactNode }) {
  return <ToastContextSpy value={toast}>{children}</ToastContextSpy>
}

function renderWithToast(ui: ReactElement) {
  return render(ui, { wrapper: ToastWrapper })
}

function baseIntelligence(overrides: Partial<ComicVineIssueIntelligence> = {}): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: '999',
    comicvine_url: null,
    series_name: 'Test Series',
    series_id: 1,
    issue_number: '1',
    name: 'Issue One',
    description: null,
    image_url: null,
    cover_date: null,
    store_date: null,
    creators: [],
    story_arcs: [],
    ...overrides,
  }
}

let transport: ReadingListTransport
let servedIntelligence: ComicVineIssueIntelligence | null
let servedSummaries: ReturnType<typeof summariesResponse>
let summariesQueue: Array<LedgerResponse | Promise<LedgerResponse>>

function summariesCalls() {
  return transport.calls('GET /api/v2/creators/summaries')
}

function summariesKeys(index: number): string[] {
  return (summariesCalls()[index]?.query.keys?.[0] ?? '').split(',').filter(Boolean)
}

function affinityCalls() {
  return transport.ledger.requests().filter((request) => request.path.endsWith('/affinity'))
}

function heldLedger<T>() {
  let resolveFn!: (value: { data: T }) => void
  const promise = new Promise<LedgerResponse>((resolve) => { resolveFn = resolve })
  return { promise, resolve: (data: T) => resolveFn({ data }) }
}

/**
 * Roll identity surface with the roll lifecycle gate exposed, so a test can
 * move between "roll pending" and "result settled" exactly as RollPage does.
 */
function GatedIdentity({ issueId = 1, rollPending = false }: { issueId?: number; rollPending?: boolean }) {
  return (
    <MemoryRouter>
      <QueryClientProvider client={queryClient}>
        <ComicIdentity issueId={issueId} showPrediction rollPending={rollPending} />
      </QueryClientProvider>
    </MemoryRouter>
  )
}

describe('Roll query gating (#7491)', () => {
  beforeEach(() => {
    servedIntelligence = null
    servedSummaries = summariesResponse({})
    summariesQueue = []
    queryClient.clear()
    const handlers: HandlerMap = {
      'GET /api/v2/issues/1/comicvine': () => ({ data: servedIntelligence }),
      'GET /api/v2/issues/1/affinity': () => ({ data: affinityInsufficientHistory(1) }),
      'GET /api/v2/creators/summaries': () =>
        (summariesQueue.length > 0 ? summariesQueue.shift()! : { data: servedSummaries }),
      'GET /api/v2/reading-orders/': () => ({ data: { reading_orders: [] } }),
      'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    }
    transport = installReadingListTransport(handlers)
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    vi.restoreAllMocks()
    expect(unhandled).toEqual([])
  })

  it('sends no creator-summaries or affinity request while a roll is pending', async () => {
    servedIntelligence = baseIntelligence({
      creators: [{ creator_id: 123, name: 'Grant Morrison', roles: ['writer'] }],
    })

    renderWithToast(<GatedIdentity rollPending />)
    await screen.findByText('Grant Morrison')

    expect(summariesCalls()).toHaveLength(0)
    expect(affinityCalls()).toHaveLength(0)
  })

  it('sends each read once when the roll settles and renders its result', async () => {
    servedIntelligence = baseIntelligence({
      creators: [{ creator_id: 123, name: 'Grant Morrison', roles: ['writer'] }],
    })
    servedSummaries = summariesResponse({
      'creator:123': { display_name: 'Grant Morrison', average_rating: 4.3, ratings_count: 17, upcoming_count: 9 },
    })

    const view = renderWithToast(<GatedIdentity rollPending />)
    await screen.findByText('Grant Morrison')
    expect(summariesCalls()).toHaveLength(0)
    expect(affinityCalls()).toHaveLength(0)

    view.rerender(<GatedIdentity />)

    await waitFor(() => expect(summariesCalls()).toHaveLength(1))
    await waitFor(() => expect(affinityCalls()).toHaveLength(1))
    expect(await screen.findByText('4.3')).toBeInTheDocument()
    expect(await screen.findByText('3.5 / 5')).toBeInTheDocument()
  })

  it('re-gates on the next roll and fires once per settled selection, never twice', async () => {
    transport.handlers['GET /api/v2/issues/2/comicvine'] = () => ({
      data: baseIntelligence({
        creators: [{ creator_id: 456, name: 'Second Creator', roles: ['artist'] }],
      }),
    })
    transport.handlers['GET /api/v2/issues/2/affinity'] = () => ({ data: affinityInsufficientHistory(2) })
    servedIntelligence = baseIntelligence({
      creators: [{ creator_id: 123, name: 'First Creator', roles: ['writer'] }],
    })
    servedSummaries = summariesResponse({
      'creator:123': { display_name: 'First Creator', average_rating: 4.0, ratings_count: 2, upcoming_count: 0 },
      'creator:456': { display_name: 'Second Creator', average_rating: 3.5, ratings_count: 1, upcoming_count: 0 },
    })

    const view = renderWithToast(<GatedIdentity />)
    await waitFor(() => expect(summariesCalls()).toHaveLength(1))
    await waitFor(() => expect(affinityCalls()).toHaveLength(1))

    // Roll Again: the previous Rate surface stays mounted, but both reads idle.
    view.rerender(<GatedIdentity rollPending />)
    expect(summariesCalls()).toHaveLength(1)
    expect(affinityCalls()).toHaveLength(1)

    // The settled pick reveals the next selection: exactly one more of each.
    view.rerender(<GatedIdentity issueId={2} />)
    await waitFor(() => expect(summariesCalls()).toHaveLength(2))
    await waitFor(() => expect(affinityCalls()).toHaveLength(2))
    expect(await screen.findByText('Second Creator')).toBeInTheDocument()

    // The following roll idles them again with no duplicate fetch.
    view.rerender(<GatedIdentity issueId={2} rollPending />)
    expect(summariesCalls()).toHaveLength(2)
    expect(affinityCalls()).toHaveLength(2)
  })

  it('coalesces identical normalized creator keys and refetches once when creator analytics invalidate', async () => {
    servedIntelligence = baseIntelligence({
      creators: [
        { creator_id: 123, name: 'Grant Morrison', roles: ['writer'] },
        { creator_id: 124, name: 'Second Creator', roles: ['artist'] },
      ],
    })
    servedSummaries = summariesResponse({
      'creator:123': { display_name: 'Grant Morrison', average_rating: 4.3, ratings_count: 17, upcoming_count: 9 },
      'creator:124': { display_name: 'Second Creator', average_rating: 3.5, ratings_count: 1, upcoming_count: 0 },
    })

    renderWithToast(
      <>
        <GatedIdentity />
        <GatedIdentity />
      </>,
    )
    await waitFor(() => expect(summariesCalls()).toHaveLength(1))
    expect(summariesKeys(0)).toEqual(['creator:123', 'creator:124'])
    await waitFor(() => expect(screen.getAllByText('4.3')).toHaveLength(2))
    expect(summariesCalls()).toHaveLength(1)

    // A manual-credit edit or saved rating invalidates the whole creator
    // prefix (invalidateAfterCreatorCreditChange / applyIssueCardMutation).
    await act(async () => {
      await queryClient.invalidateQueries({ queryKey: queryKeys.creators.all })
    })
    await waitFor(() => expect(summariesCalls()).toHaveLength(2))
    expect(summariesKeys(1)).toEqual(summariesKeys(0))
  })

  it('aborts an in-flight creator-summaries request when the next roll starts', async () => {
    const getSummaries = vi.spyOn(creatorsApi, 'getSummaries')
    const held = heldLedger<ReturnType<typeof summariesResponse>>()
    summariesQueue.push(held.promise)
    servedIntelligence = baseIntelligence({
      creators: [{ creator_id: 321, name: 'Held Creator', roles: ['writer'] }],
    })

    const view = renderWithToast(<GatedIdentity />)
    await waitFor(() => expect(summariesCalls()).toHaveLength(1))
    const signal = getSummaries.mock.calls[0]?.[1]?.signal
    expect(signal?.aborted).toBe(false)

    view.rerender(<GatedIdentity rollPending />)
    await waitFor(() => expect(signal?.aborted).toBe(true))

    held.resolve(summariesResponse({
      'creator:321': { display_name: 'Held Creator', average_rating: 4.0, ratings_count: 1, upcoming_count: 0 },
    }))
  })
})

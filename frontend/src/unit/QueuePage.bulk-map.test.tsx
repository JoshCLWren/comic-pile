import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import QueuePage from '../pages/QueuePage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import { writeRollSnoozes } from '../services/api-roll'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import type { ThreadListItem } from '../types'

class NoopIntersectionObserver {
  observe(): void { /* no-op */ }
  unobserve(): void { /* no-op */ }
  disconnect(): void { /* no-op */ }
  takeRecords(): IntersectionObserverEntry[] { return [] }
}

interface Deferred<T> {
  promise: Promise<T>
  resolve: (value: T) => void
  reject: (reason?: unknown) => void
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

type MappingStatus = NonNullable<ThreadListItem['comicvine_mapping']>['status']

let transport: ReadingListTransport
let servedActive: ThreadListItem[]
let servedNextPageToken: string | null
let nextPageResponses: Array<LedgerResponse | Promise<LedgerResponse>>

function threadRow(id: number, title: string, status: MappingStatus): ThreadListItem {
  const confirmed = status === 'fully_mapped' ? 5 : status === 'partial' ? 2 : 0
  const needsReview = status === 'needs_review' ? 5 : 0
  return {
    id,
    title,
    status: 'active',
    queue_position: id,
    issues_remaining: 5,
    total_issues: 5,
    is_blocked: false,
    blocking_reasons: [],
    created_at: '2026-01-01T00:00:00Z',
    last_activity_at: null,
    manual_creator_credits: [],
    tags: [],
    comicvine_mapping: {
      status,
      tracked_issue_count: 5,
      metadata_missing_count: 0,
      confirmed_issue_count: confirmed,
      needs_mapping_count: status === 'fully_mapped' || status === 'needs_review' ? 0 : 5 - confirmed,
      needs_review_count: needsReview,
    },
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
    (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.page_token?.[0],
  )
}

interface OriginThread {
  threadId: number
  title: string
}

const ORIGIN_THREADS = new Map<number, OriginThread>([
  [101, { threadId: 1, title: 'Batman' }],
  [201, { threadId: 2, title: 'Superman' }],
])

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  writeRollSnoozes([])
  servedActive = [
    threadRow(1, 'Batman', 'unresolved'),
    threadRow(2, 'Superman', 'partial'),
    threadRow(3, 'Wonder Woman', 'fully_mapped'),
  ]
  servedNextPageToken = null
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
                  threads: [threadRow(2, 'Superman', 'partial')],
                  next_page_token: null,
                  total_count: 2,
                  active_count: 2,
                  filtered_count: 2,
                },
              }
        }
        return {
          data: {
            threads: servedActive,
            next_page_token: servedNextPageToken,
            total_count: servedActive.length,
            active_count: servedActive.length,
            filtered_count: servedActive.length,
          },
        }
      }
      return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
    },
    'GET /api/v2/comicvine/search/series': (request) => {
      const q = request.query.q?.[0] ?? ''
      return {
        data: {
          query: q,
          results: [{
            comicvine_volume_id: 9001,
            name: q,
            publisher: 'DC',
            start_year: 1940,
            issue_count: 10,
            site_detail_url: null,
            image_url: null,
          }],
          total_available: 1,
          offset: 0,
          limit: 20,
          has_more: false,
          next_offset: null,
        },
      }
    },
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [{ id: 101, thread_id: 1, issue_number: '1', status: 'unread', position: 1, created_at: '2026-01-01T00:00:00Z', read_at: null }],
        total_count: 1,
        page_size: 100,
        next_page_token: null,
      },
    }),
    'GET /api/v2/threads/2/issues': () => ({
      data: {
        issues: [{ id: 201, thread_id: 2, issue_number: '1', status: 'unread', position: 1, created_at: '2026-01-01T00:00:00Z', read_at: null }],
        total_count: 1,
        page_size: 100,
        next_page_token: null,
      },
    }),
    'POST /api/v2/seriesMappings:preview': (request) => {
      const body = jsonBody<{ origin_issue_id?: number }>(request)
      const origin = ORIGIN_THREADS.get(body.origin_issue_id ?? 101) ?? ORIGIN_THREADS.get(101)!
      const originIssueId = body.origin_issue_id ?? 101
      return {
        data: {
          preview_token: 'preview-tok',
          scope: {
            status: 'available',
            scope_key: 'scope-key',
            origin_issue_id: originIssueId,
            series_label: origin.title,
            basis: 'evidence',
          },
          provider_series: null,
          counts: {
            already_confirmed: 0,
            safe_exact_match: 1,
            needs_review_ambiguous: 0,
            needs_review_conflict: 0,
            unresolved: 0,
            excluded_special: 0,
          },
          rows: [{
            row_id: `issue:${originIssueId}`,
            issue_id: originIssueId,
            issue_number: '1',
            title: `${origin.title} #1`,
            classification: 'safe_exact_match',
            thread_id: origin.threadId,
            thread_title: origin.title,
            current_mapping_status: null,
            proposed_mapping: true,
            default_selected: true,
            reason: null,
          }],
          issued_at: 1700000000,
          expires_at: null,
        },
      }
    },
    'POST /api/v2/series-mapping-commits': (request) => {
      const body = jsonBody<{ approved_row_ids?: string[] }>(request)
      const confirmed = (body.approved_row_ids ?? []).map((rowId) => Number(rowId.replace('issue:', '')))
      return {
        data: {
          idempotency_key: 'queue-mapping-1-101-9001-1700000000',
          confirmed_issue_ids: confirmed,
          already_confirmed_issue_ids: [],
          needs_review_issue_ids: [],
          hydration_queued_issue_ids: confirmed,
          series_mapping: {
            provider: 'comicvine',
            external_id: '9001',
            status: 'confirmed',
            evidence_source: 'user_series_confirmation',
          },
        },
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

async function openBulkMap(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole('button', { name: 'More' }))
  await user.click(await screen.findByRole('menuitem', { name: /match series to comicvine/i }))
}

describe('QueuePage bulk mapping wiring', () => {
  it('offers only series that still need mapping to the bulk dialog', async () => {
    const user = userEvent.setup()
    renderQueue()

    await openBulkMap(user)

    // The captured batch is exactly the unmapped series: Batman, then
    // Superman — Wonder Woman (fully mapped) never enters the run.
    const dialog = await screen.findByTestId('queue-map-series-dialog')
    expect(within(dialog).getByText(/Series 1 of 2/)).toBeInTheDocument()
    await user.click(within(dialog).getByTestId('queue-map-series-skip'))

    const nextDialog = await screen.findByTestId('queue-map-series-dialog')
    expect(within(nextDialog).getByText(/Series 2 of 2/)).toBeInTheDocument()
    await waitFor(() =>
      expect(transport.calls('GET /api/v2/comicvine/search/series').some((r) => r.query.q?.[0] === 'Superman')).toBe(true),
    )
    const currentDialog = await screen.findByTestId('queue-map-series-dialog')
    await user.click(within(currentDialog).getByTestId('queue-map-series-skip'))
    const results = await screen.findByTestId('queue-bulk-map-series-results')
    expect(within(results).getByTestId('queue-bulk-map-series-count-skipped')).toHaveAttribute('data-count', '2')
    expect(within(results).queryByText(/Wonder Woman/)).not.toBeInTheDocument()
  })

  it('opens the bulk dialog from the queue controls', async () => {
    const user = userEvent.setup()
    renderQueue()

    await openBulkMap(user)

    expect(await screen.findByTestId('queue-map-series-dialog')).toBeInTheDocument()
  })

  it('disables the bulk action when every series is mapped', async () => {
    const user = userEvent.setup()
    servedActive = [threadRow(1, 'Batman', 'fully_mapped')]
    renderQueue()

    await user.click(await screen.findByRole('button', { name: 'More' }))
    expect(await screen.findByRole('menuitem', { name: /match series to comicvine/i }))
      .toHaveAttribute('aria-disabled', 'true')
    expect(screen.queryByTestId('queue-map-series-dialog')).not.toBeInTheDocument()
    expect(screen.queryByTestId('queue-bulk-map-series-preparing')).not.toBeInTheDocument()
  })

  it('keeps the bulk action reachable while unread queue pages remain', async () => {
    // Issue #3922: the reader must be able to start a run even when no loaded
    // row needs mapping, because an unread page can still hold unmapped series.
    const user = userEvent.setup()
    servedActive = [threadRow(1, 'Batman', 'fully_mapped')]
    servedNextPageToken = 'page-2'
    renderQueue()

    await user.click(await screen.findByRole('button', { name: 'More' }))
    expect(await screen.findByRole('menuitem', { name: /match series to comicvine/i }))
      .not.toHaveAttribute('aria-disabled', 'true')
  })

  it('reads the remaining queue pages before the batch is captured', async () => {
    const user = userEvent.setup()
    servedActive = [threadRow(1, 'Batman', 'unresolved')]
    servedNextPageToken = 'page-2'
    const gate = deferred<LedgerResponse>()
    nextPageResponses.push(gate.promise)

    renderQueue()
    await openBulkMap(user)

    // The batch is not captured from the first page alone: the preparing
    // dialog reports the scope found so far while the drain reads page two.
    const preparing = await screen.findByTestId('queue-bulk-map-series-preparing')
    expect(preparing).toHaveTextContent('1 series found so far')
    await waitFor(() => expect(nextPageCalls()).toHaveLength(1))
    expect(screen.queryByTestId('queue-map-series-dialog')).not.toBeInTheDocument()

    gate.resolve({
      data: {
        threads: [threadRow(2, 'Justice League America', 'needs_review')],
        next_page_token: null,
        total_count: 2,
        active_count: 2,
        filtered_count: 2,
      },
    })

    const dialog = await screen.findByTestId('queue-map-series-dialog')
    expect(within(dialog).getByText(/Series 1 of 2/)).toBeInTheDocument()
    await user.click(within(dialog).getByTestId('queue-map-series-skip'))
    const nextDialog = await screen.findByTestId('queue-map-series-dialog')
    expect(within(nextDialog).getByText(/Series 2 of 2/)).toBeInTheDocument()
    await waitFor(() =>
      expect(transport.calls('GET /api/v2/comicvine/search/series').some((r) => r.query.q?.[0] === 'Justice League America')).toBe(true),
    )
  })

  it('stops preparing and draining once the batch is captured', async () => {
    const user = userEvent.setup()
    servedActive = [threadRow(1, 'Batman', 'unresolved')]
    servedNextPageToken = 'page-2'
    renderQueue()

    await openBulkMap(user)

    // Page two drains, the batch captures, and the mapping dialog opens on
    // Batman with Superman next in the run.
    const dialog = await screen.findByTestId('queue-map-series-dialog')
    await waitFor(() => expect(nextPageCalls()).toHaveLength(1))
    expect(screen.queryByTestId('queue-bulk-map-series-preparing')).not.toBeInTheDocument()

    // Confirm Batman's mapping through the real dialog flow: volume search,
    // preview approval, commit. The saved mapping resets the Queue loader
    // (first page refetches with its cursor back), but the settled run must
    // not drain again or reopen the preparing dialog beneath Superman.
    await user.click(await within(dialog).findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))
    await waitFor(() => expect(transport.calls('POST /api/v2/series-mapping-commits')).toHaveLength(1))

    const nextDialog = await screen.findByTestId('queue-map-series-dialog')
    await waitFor(() =>
      expect(transport.calls('GET /api/v2/comicvine/search/series').some((r) => r.query.q?.[0] === 'Superman')).toBe(true),
    )
    expect(within(nextDialog).getByText(/Series 2 of 2/)).toBeInTheDocument()
    expect(nextPageCalls()).toHaveLength(1)
    expect(screen.queryByTestId('queue-bulk-map-series-preparing')).not.toBeInTheDocument()
  })

  it('drains again only when a fresh run opens after the settled one', async () => {
    const user = userEvent.setup()
    servedActive = [threadRow(1, 'Batman', 'unresolved')]
    servedNextPageToken = 'page-2'
    const gate = deferred<LedgerResponse>()
    nextPageResponses.push(gate.promise)
    renderQueue()

    await openBulkMap(user)
    await screen.findByTestId('queue-bulk-map-series-preparing')
    await waitFor(() => expect(nextPageCalls()).toHaveLength(1))

    // Close mid-preparation: nothing was captured, so reopening is a fresh
    // run and the preparing dialog re-arms instead of resuming a batch.
    await user.click(within(screen.getByRole('dialog', { name: 'Match Series' })).getByLabelText('Close modal'))
    await waitFor(() => expect(screen.queryByTestId('queue-bulk-map-series-preparing')).not.toBeInTheDocument())

    await openBulkMap(user)
    expect(await screen.findByTestId('queue-bulk-map-series-preparing')).toBeInTheDocument()

    gate.resolve({
      data: {
        threads: [threadRow(2, 'Superman', 'partial')],
        next_page_token: null,
        total_count: 2,
        active_count: 2,
        filtered_count: 2,
      },
    })
    expect(await screen.findByTestId('queue-map-series-dialog')).toBeInTheDocument()
  })

  it('reports a queue scope it could not finish loading', async () => {
    const user = userEvent.setup()
    servedActive = [threadRow(1, 'Batman', 'unresolved')]
    servedNextPageToken = 'page-2'
    nextPageResponses.push({ status: 500, data: { detail: 'next page unavailable' } })
    renderQueue()

    await openBulkMap(user)

    // A failed page stops the drain instead of retrying forever, and the
    // captured batch carries the incomplete warning into the mapping dialog.
    const dialog = await screen.findByTestId('queue-map-series-dialog')
    expect(within(dialog).getByTestId('queue-map-series-incomplete-warning')).toBeInTheDocument()
    expect(nextPageCalls().length).toBeGreaterThan(0)
  })
})

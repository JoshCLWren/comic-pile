import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { CblSourceDetailPanel } from '../components/CblSourceDetailPanel'
import { ToastProvider } from '../contexts/ToastProvider'
import type { CBLSourceEntryDetail } from '../services/api-cbl-sources'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import { pageAt } from './testUtils/cblSourceFixtures'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import {
  CBL_SOURCE_PAGE_SIZE as PAGE_SIZE,
  nextCblSourcePageParam,
} from '../utils/cblSourcePaging'

type DetailResponder = (offset: number) => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let detailResponder: DetailResponder

function detailCalls() {
  return transport.calls('GET /api/v2/cblSources/7')
}

/** One exact occurrence with no provider identity: a plain reference row. */
function leanEntryAt(position: number): CBLSourceEntryDetail {
  return {
    position,
    series_name: 'Ultimate Spider-Man',
    issue_number: String(position),
    volume_year: 2000,
    publication_year: 2000,
  }
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <ToastProvider>
        <MemoryRouter initialEntries={['/cbl-sources?list=7']}>
          <CblSourceDetailPanel listId={7} />
        </MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  detailResponder = (offset) => ({ data: pageAt(offset) })
  const handlers: HandlerMap = {
    'GET /api/v2/cblSources/7': (request) => detailResponder(
      Number(request.query.offset?.[0] ?? 0),
    ),
    // Paging must not depend on ownership evidence. An unavailable preview
    // keeps every row a plain reference and issues no row-action requests.
    'GET /api/v2/cblSources/7/adoptionPreview': () => ({
      status: 500,
      data: { detail: 'preview unavailable' },
    }),
    'GET /api/v2/cblSources/7/readingListRelationships': () => ({
      data: {
        source_id: 7,
        source_revision_sha: 'abcdef1234567890',
        source_occurrence_count: 0,
        relationships: [],
      },
    }),
    'GET /api/v2/reading-orders/': () => ({ data: { reading_orders: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('CblSourceDetailPanel paging', () => {
  it('pages beyond 2,000 positions with the next bounded cursor', () => {
    // Smallest input that still crosses the 2,000-position boundary: one full
    // 200-position page whose last served position is 2,000.
    const boundaryPage = pageAt(2000 - PAGE_SIZE + 1)
    expect(boundaryPage.entries.at(-1)?.position).toBe(2000)
    expect(nextCblSourcePageParam(boundaryPage)).toBe(2001)

    // A later full page keeps advancing by position, never by row count.
    const deepPage = pageAt(2200 - PAGE_SIZE + 1)
    expect(deepPage.entries.at(-1)?.position).toBe(2200)
    expect(nextCblSourcePageParam(deepPage)).toBe(2201)

    // A short page is the end: no cursor, so no unbounded follow-up request.
    expect(nextCblSourcePageParam(pageAt(2201))).toBeUndefined()
  })

  it('requests bounded pages, advances by the last served position, and stops at the end', async () => {
    // Smallest collection with a second page: exactly one full 200-position
    // page plus one row.
    const total = PAGE_SIZE + 1
    detailResponder = (offset) => {
      const start = offset === 0 ? 1 : offset
      const count = Math.max(0, Math.min(PAGE_SIZE, total - start + 1))
      return {
        data: {
          ...pageAt(offset),
          entries_total: total,
          entries_offset: offset,
          entries: Array.from({ length: count }, (_, index) => leanEntryAt(start + index)),
        },
      }
    }
    renderPanel()
    await screen.findByTestId('cbl-source-detail')

    expect(detailCalls()).toHaveLength(1)
    expect(detailCalls()[0]!.query.offset?.[0]).toBe('0')
    expect(detailCalls()[0]!.query.limit?.[0]).toBe('200')

    // Query the pager button by structure and compare its text directly:
    // role/text queries rescan every rendered row on each DOM mutation.
    const pager = () => {
      const button = screen.getByTestId('cbl-source-detail').querySelector(':scope > button')
      if (!button) throw new Error('Show more positions button is not rendered')
      return button
    }
    expect(pager()).toHaveTextContent(`200 of ${total}`)

    fireEvent.click(pager())
    // Wait for the rendered result of this page, not just the request: the
    // last row arriving is what retires the pager.
    await waitFor(() => expect(screen.getByTestId(`cbl-source-entry-${total}`)).toBeInTheDocument())

    expect(detailCalls()).toHaveLength(2)
    expect(detailCalls()[1]!.query.offset?.[0]).toBe(String(PAGE_SIZE + 1))
    expect(detailCalls().every((call) => call.query.limit?.[0] === '200')).toBe(true)
    expect(screen.queryByRole('button', { name: /Show more positions/ })).not.toBeInTheDocument()
  })
})

import type { ReactNode } from 'react'
import { render, screen, within } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { OptionalReadingCards } from '../pages/RollPage/components/OptionalReadingCards'
import { SeriesPanel } from '../pages/RollPage/components/SeriesPanel'
import type { RatingThread } from '../pages/RollPage/types'
import { queryKeys } from '../query/queryKeys'
import type { ReaderContextResponse, ReaderContextSeries } from '../services/api-reader-context'
import { formatCalendarDate } from '../utils/dateFormat'
import { cast } from '../utils/cast'

// #6875: the Reading Context rows show when the reader actually read and rated
// each comic, as local calendar dates with the year, and never substitute
// another date when one is missing.

const originalTz = process.env.TZ

// Restore TZ exactly: assigning an undefined capture coerces to the string
// "undefined" and leaks an invalid TZ into later files sharing this worker
// process (vmThreads pool), so an originally-absent TZ must be deleted.
function restoreOriginalTz() {
  if (originalTz === undefined) {
    delete process.env.TZ
  } else {
    process.env.TZ = originalTz
  }
}

function renderWithCards(ui: ReactNode, issueIds: number[]) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  // Seed the batched and per-row card queries so nothing reaches the network.
  client.setQueryData(queryKeys.issueCards.list(issueIds), [])
  for (const id of issueIds) client.setQueryData(queryKeys.issueCards.list([id]), [])
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>{ui}</MemoryRouter>
    </QueryClientProvider>,
  )
}

const series: ReaderContextSeries = {
  identity_source: 'comicvine',
  canonical_series_id: '6875',
  series_name: 'Dated Run',
  average_rating: 3.25,
  ratings_count: 2,
  previous_issue: {
    issue_id: 13,
    issue_number: '3',
    rating: 2.0,
    read_at: null,
    rated_at: '2026-12-01T12:00:00.000Z',
  },
  recent_ratings: [
    {
      issue_id: 11,
      issue_number: '1',
      rating: 4.5,
      read_at: '2026-12-08T15:00:00.000Z',
      rated_at: '2026-12-10T18:00:00.000Z',
    },
    {
      issue_id: 14,
      issue_number: '4',
      rating: 4.0,
      read_at: '2026-12-09T14:00:00.000Z',
      rated_at: '2026-12-09T20:00:00.000Z',
    },
  ],
  highest_rating: 4.5,
  lowest_rating: 2.0,
}

describe('Reading Context read and rating dates', () => {
  beforeEach(() => {
    process.env.TZ = 'America/Chicago'
  })
  afterEach(() => {
    restoreOriginalTz()
    // Exact restoration: key absent iff it was absent at capture. The old
    // `process.env.TZ = originalTz` failed this whenever TZ was unset
    // (value became the string "undefined"), which leaked under a
    // shared-process pool but was invisible under per-file forks processes.
    expect(process.env.TZ).toBe(originalTz)
    expect('TZ' in process.env).toBe(originalTz !== undefined)
  })

  it('restores TZ exactly, deleting it when it was originally unset', () => {
    process.env.TZ = 'Pacific/Kiritimati'
    restoreOriginalTz()
    expect(process.env.TZ).toBe(originalTz)
    expect('TZ' in process.env).toBe(originalTz !== undefined)
  })

  it('formats a local calendar date with its year and rejects bad input', () => {
    // 05:30 UTC on Dec 11 is still Dec 10 in Chicago.
    expect(formatCalendarDate('2026-12-11T05:30:00.000Z')).toBe('Dec 10, 2026')
    expect(formatCalendarDate(null)).toBe('')
    expect(formatCalendarDate('not a date')).toBe('')
  })

  it('shows read and rating dates beside the previous issue and recent ratings', () => {
    renderWithCards(<SeriesPanel series={series} />, [13, 11, 14])
    const labels = screen.getAllByTestId('read-rated-dates').map((node) => node.textContent)
    expect(labels).toEqual([
      // Legacy read with no recorded read time: only the rating date.
      'Rated Dec 1, 2026',
      // Rating edited two days after the read.
      'Read Dec 8, 2026 · Rated Dec 10, 2026',
      // Same local day collapses into one label.
      'Read and rated Dec 9, 2026',
    ])
  })

  it('dates nearby issues truthfully, leaving unread and undated rows bare', () => {
    const context: ReaderContextResponse = {
      issue_id: 14,
      series: { ...series, identity_source: 'unavailable', previous_issue: null, recent_ratings: [] },
      crossovers: [],
      local_chain: {
        edges: [],
        issues: [
          {
            issue_id: 12, issue_number: '2', position: 2, status: 'read', relation: 'previous',
            rating: null, read_at: '2026-12-11T05:30:00.000Z', rated_at: null, crossover_memberships: [],
          },
          {
            issue_id: 13, issue_number: '3', position: 3, status: 'read', relation: 'previous',
            rating: null, read_at: 'garbage', rated_at: null, crossover_memberships: [],
          },
          {
            issue_id: 14, issue_number: '4', position: 4, status: 'unread', relation: 'current',
            rating: null, read_at: null, rated_at: null, crossover_memberships: [],
          },
        ],
      },
    }
    renderWithCards(
      <OptionalReadingCards
        activeRatingThread={cast<RatingThread>({ id: 1, title: 'Dated Run', issue_id: 14 })}
        readerContext={context}
        isReaderContextLoading={false}
        readerContextError={null}
        readingContextRequested
        readingBoundariesRequested={false}
        readingOrders={[]}
        readingOrdersIsLoading={false}
        readingOrdersError={null}
        connectedThreads={[]}
        connectedThreadsIsLoading={false}
        connectedThreadsError={null}
        onShowContext={() => undefined}
        onShowBoundaries={() => undefined}
      />,
      [12, 13, 14],
    )
    const nearby = screen.getByRole('region', { name: 'Nearby issues in this series' })
    const labels = within(nearby).getAllByTestId('read-rated-dates').map((node) => node.textContent)
    // Read late on Dec 10 in Chicago; the unparseable and missing dates render nothing.
    expect(labels).toEqual(['Read Dec 10, 2026'])
    expect(nearby).not.toHaveTextContent('Invalid Date')
  })
})

/**
 * Issue #6035: creator exploration uses real scoped data for its cover strip
 * and an accessible, aligned comparison matrix. No fabricated art or metrics.
 */
import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import CreatorDetailPage from '../pages/CreatorDetailPage'
import CreatorComparisonPage from '../pages/CreatorComparisonPage'
import type { CreatorComparisonResponse } from '../types/index'
import type { IssueCard } from '../services/issueCardsApi'

const COVERED_CARD: IssueCard = {
  issue_id: 11,
  thread_id: 1,
  thread_title: 'Saga',
  issue_number: '1',
  status: 'read',
  rating: 4.5,
  read_at: '2026-01-02T00:00:00Z',
  mapping_state: 'confirmed',
  has_confirmed_identity: true,
  comicvine_issue_id: '4000-1',
  cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_small/saga1.jpg',
}

function detailResponse() {
  return {
    summary: {
      canonical_creator_key: 'creator:7',
      display_name: 'Test Creator',
      normalized_roles: ['writer'],
      average_rating: 4.5,
      ratings_count: 1,
      read_unrated_count: 0,
      upcoming_count: 0,
    },
    coverage: {
      rated_issues_total: 1,
      rated_issues_with_creator_metadata: 1,
      ratings_complete: true,
      read_unrated_issues_total: 0,
      read_unrated_issues_with_creator_metadata: 0,
      read_unrated_complete: true,
      unread_issues_total: 0,
      unread_issues_with_creator_metadata: 0,
      upcoming_complete: true,
    },
    role_stats: [],
    rating_distribution: null,
    insights: null,
    series_groups: [],
    series_groups_total: 0,
    series_groups_complete: true,
    rated_population_scope: 'headline_roles_only' as const,
    headline_roles: ['writer'],
    rated_issues: [{
      issue_id: 11,
      issue_number: '1',
      thread_id: 1,
      thread_title: 'Saga',
      status: 'read',
      roles: ['writer'],
      effective_rating: 4.5,
      rating_timestamp: '2026-01-02T00:00:00Z',
      sort_key: '11',
    }],
    read_unrated_issues: [],
    upcoming_issues: [],
    next_cursor: null,
  }
}

let transport: ReadingListTransport
let servedDetail: ReturnType<typeof detailResponse>
let servedCards: IssueCard[]

function comparisonResponse(): CreatorComparisonResponse {
  const common = {
    normalized_roles: ['writer'],
    median_rating: 4,
    rating_distribution: { '4': 1 },
    top_rating_rate: 0.25,
    role_stats: [],
    strongest_series: [],
    min_rated_issues_per_series: 5,
    unread_upcoming_count: 2,
    read_unrated_count: 0,
    unread_issue_refs: [],
    read_unrated_issue_refs: [],
    max_issue_refs_per_group: 5,
    insufficient_data: false,
  }
  return {
    comparisons: {
      'creator:7': { ...common, canonical_creator_key: 'creator:7', display_name: 'First Creator', average_rating: 4.5, ratings_count: 2 },
      'creator:12': { ...common, canonical_creator_key: 'creator:12', display_name: 'Second Creator', average_rating: 3.5, ratings_count: 4 },
    },
    coverage: {
      rated_issues_total: 6,
      rated_issues_with_creator_metadata: 6,
      ratings_complete: true,
      read_unrated_issues_total: 0,
      read_unrated_issues_with_creator_metadata: 0,
      read_unrated_complete: true,
      unread_issues_total: 4,
      unread_issues_with_creator_metadata: 4,
      upcoming_complete: true,
    },
    insufficient_data_keys: [],
  }
}

function renderDetail() {
  return render(
    <MemoryRouter initialEntries={['/creators/creator%3A7']}>
      <Routes>
        <Route path="/creators/:creatorKey" element={<CreatorDetailPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

function renderComparison() {
  return render(
    <MemoryRouter initialEntries={['/creators/compare?keys=creator%3A7,creator%3A12']}>
      <Routes>
        <Route path="/creators/compare" element={<CreatorComparisonPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

beforeEach(() => {
  servedDetail = detailResponse()
  servedCards = []
  transport = installReadingListTransport({
    'GET /api/v2/creators/creator%3A7': () => ({ data: servedDetail }),
    'GET /api/v2/creators/compare': () => ({ data: comparisonResponse() }),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return {
        data: { items: servedCards.filter((card) => body.issue_ids.includes(card.issue_id)) },
      }
    },
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

function cardCalls(): Array<{ issue_ids: number[] }> {
  return transport.calls('POST /api/v2/issues/cards').map((request) => jsonBody<{ issue_ids: number[] }>(request))
}

describe('Night Shift creator detail cover strip (#6035)', () => {
  it('renders real owned art from the single bounded card batch', async () => {
    servedCards = [COVERED_CARD]
    renderDetail()

    const strip = await screen.findByTestId('creator-cover-strip')
    await waitFor(() => expect(cardCalls()).toContainEqual({ issue_ids: [11] }))
    expect(within(strip).getByRole('img', { name: 'Cover for Saga #1' })).toHaveAttribute(
      'src',
      'https://comicvine.gamespot.com/a/uploads/scale_small/saga1.jpg',
    )
    expect(screen.getByText(/personal ratings from your own reading history/i)).toBeInTheDocument()
  })

  it('omits the strip instead of inventing art when no real cover exists', async () => {
    servedCards = []
    renderDetail()
    await waitFor(() => expect(cardCalls()).toContainEqual({ issue_ids: [11] }))
    expect(screen.queryByTestId('creator-cover-strip')).not.toBeInTheDocument()
  })
})

/**
 * Structural guard for the #6329 summary-strip layout fix.
 *
 * jsdom cannot resolve flex/grid cross-axis stretch or `object-fit`, so the
 * rendered geometry (2:3 frame boxes under long summary text, contained
 * mixed-ratio artwork) is proven in
 * `src/test/issue-6329-creator-cover-strip.spec.ts`. This block pins the DOM
 * contract that spec relies on: the strip starts on its cross axis and the
 * shared cover renders contained artwork by default, so a caller cannot
 * silently reintroduce the stretched frame.
 */
describe('creator summary covers keep undistorted artwork (#6329)', () => {
  /** Three rated issues, so the strip renders the reported three-cover layout. */
  function threeIssueDetailResponse() {
    const issues = [
      { issue_id: 11, thread_title: 'Wolverine', issue_number: '1' },
      { issue_id: 12, thread_title: 'Hellboy', issue_number: '2' },
      { issue_id: 13, thread_title: 'B.P.R.D.', issue_number: '3' },
    ]
    return {
      ...detailResponse(),
      summary: {
        canonical_creator_key: 'creator:7',
        display_name: 'Test Creator',
        normalized_roles: ['writer'],
        average_rating: 4.8,
        ratings_count: 3,
        read_unrated_count: 0,
        upcoming_count: 0,
      },
      rated_issues: issues.map((issue) => ({
        issue_id: issue.issue_id,
        issue_number: issue.issue_number,
        thread_id: issue.issue_id,
        thread_title: issue.thread_title,
        status: 'read' as const,
        roles: ['writer'],
        effective_rating: 4.8,
        rating_timestamp: '2026-01-02T00:00:00Z',
        sort_key: String(issue.issue_id),
      })),
    }
  }

  function coveredCard(issue: { issue_id: number; thread_title: string; issue_number: string }, coverImageUrl = COVERED_CARD.cover_image_url): IssueCard {
    return { ...COVERED_CARD, ...issue, cover_image_url: coverImageUrl }
  }

  it('renders every mixed-ratio cover from the one card batch and starts the strip on its cross axis', async () => {
    servedDetail = threeIssueDetailResponse()
    servedCards = [
      coveredCard({ issue_id: 11, thread_title: 'Wolverine', issue_number: '1' }),
      coveredCard({ issue_id: 12, thread_title: 'Hellboy', issue_number: '2' }),
      coveredCard({ issue_id: 13, thread_title: 'B.P.R.D.', issue_number: '3' }),
    ]
    renderDetail()

    const strip = await screen.findByTestId('creator-cover-strip')
    // One bounded batch for the visible ids, never per-cover fan-out.
    await waitFor(() => expect(cardCalls()).toContainEqual({ issue_ids: [11, 12, 13] }))
    const covers = within(strip).getAllByTestId('creator-cover-strip-cover')
    expect(covers).toHaveLength(3)
    expect(
      covers.map((cover) => within(cover).getByRole('img').getAttribute('alt')),
    ).toEqual([
      'Cover for Wolverine #1',
      'Cover for Hellboy #2',
      'Cover for B.P.R.D. #3',
    ])

    // The strip starts on its cross axis, so the grid row height cannot
    // stretch the 2:3 frames, and each frame declares its aspect ratio.
    expect(strip).toHaveClass('items-start')
    expect(strip).toHaveClass('self-start')
    for (const cover of covers) {
      expect(cover).toHaveStyle({ aspectRatio: '2 / 3' })
      expect(cover).toHaveClass('shrink-0')
      expect(within(cover).getByRole('img')).toHaveClass('object-contain')
    }
  })

  it('omits a cover with no persisted art instead of inventing artwork', async () => {
    servedDetail = threeIssueDetailResponse()
    servedCards = [
      coveredCard({ issue_id: 11, thread_title: 'Wolverine', issue_number: '1' }),
      coveredCard({ issue_id: 12, thread_title: 'Hellboy', issue_number: '2' }, null),
    ]
    renderDetail()

    const strip = await screen.findByTestId('creator-cover-strip')
    await waitFor(() => expect(cardCalls()).toContainEqual({ issue_ids: [11, 12, 13] }))
    expect(within(strip).getAllByTestId('creator-cover-strip-cover')).toHaveLength(1)
  })
})

describe('Night Shift creator comparison matrix (#6035)', () => {
  it('exposes aligned, labelled personal metrics from the scoped projection', async () => {
    renderComparison()

    const table = await screen.findByRole('table')
    expect(within(table).getByRole('columnheader', { name: 'First Creator' })).toBeInTheDocument()
    expect(within(table).getByRole('columnheader', { name: 'Second Creator' })).toBeInTheDocument()
    expect(within(table).getByRole('rowheader', { name: 'Your average' })).toBeInTheDocument()
    const averageRow = within(table).getByRole('rowheader', { name: 'Your average' }).parentElement
    expect(averageRow).toHaveTextContent('4.5')
    expect(averageRow).toHaveTextContent('3.5')
    expect(within(table).getByRole('rowheader', { name: 'Rated issues' }).parentElement).toHaveTextContent('2')
    expect(screen.getAllByTestId('creator-comparison-card')).toHaveLength(2)
  })
})

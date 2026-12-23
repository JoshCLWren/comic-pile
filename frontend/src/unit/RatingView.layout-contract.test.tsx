import { affinityInsufficientHistory } from './affinityFixtures'
import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import { RatingView } from '../pages/RollPage/components/RatingView'
import { ToastProvider } from '../contexts/ToastProvider'
import { ROLL_WORKSPACE_TRACKS } from '../pages/RollPage/workspaceLayout'
import type { RatingViewData } from '../pages/RollPage/useRatingView'
import type { ReaderContextResponse } from '../types'

let transport: ReadingListTransport

beforeEach(() => {
  transport = installReadingListTransport({
    'GET /api/v2/issues/100/affinity': () => ({ data: affinityInsufficientHistory(100) }),
    'GET /api/v2/issues/100/reader-context': () => ({
      data: {
        issue_id: 100,
        series: {
          identity_source: 'unavailable',
          canonical_series_id: null,
          series_name: null,
          average_rating: null,
          ratings_count: 0,
          previous_issue: null,
          recent_ratings: [],
          highest_rating: null,
          lowest_rating: null,
        },
        crossovers: [],
        local_chain: {
          issues: [{
            issue_id: 100,
            issue_number: '3',
            position: 1,
            status: 'unread',
            relation: 'current',
            rating: null,
            crossover_memberships: [],
          }],
          edges: [],
        },
      },
    }),
    'GET /api/v2/issues/100/comicvine': () => ({ data: null }),
    'GET /api/v2/comicvine/issues/100/identity': () => ({
      data: {
        issue_id: 100,
        thread_id: 1,
        thread_title: 'Saga',
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }),
    'GET /api/v2/tags/effective/issues/100': () => ({
      data: { target_type: 'Issue', target_id: 100, direct_tags: [], effective_tags: [] },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

const populatedReaderContext: ReaderContextResponse = {
  issue_id: 100,
  series: {
    identity_source: 'comicvine',
    canonical_series_id: 's1',
    series_name: 'Saga',
    average_rating: 4,
    ratings_count: 1,
    previous_issue: null,
    recent_ratings: [],
    highest_rating: 5,
    lowest_rating: 1,
  },
  crossovers: [],
  local_chain: { issues: [], edges: [] },
}

function makeRatingViewData(overrides: Partial<RatingViewData> = {}): RatingViewData {
  const thread = overrides.activeRatingThread ?? {
    id: 1,
    title: 'Saga',
    issues_remaining: 5,
    total_issues: 10,
    issue_number: '3',
    next_issue_number: '4',
    reading_progress: 'in_progress',
    queue_position: 0,
    issue_id: 100,
    next_issue_id: 101,
  }
  return {
    activeRatingThread: thread,
    currentDie: 6,
    rolledResult: 3,
    rating: 3.0,
    predictedDie: 8,
    errorMessage: '',
    rateIsPending: false,
    rerollIsPending: false,
    onUpdateRating: vi.fn(),
    onSubmitRating: vi.fn(),
    onReroll: vi.fn().mockResolvedValue(undefined),
    onCancel: vi.fn(),
    onRefreshThread: vi.fn(),
    readerContext: null,
    isReaderContextLoading: false,
    readerContextError: null,
    ratingViewTopRef: null,
    issuesRemaining: thread.issues_remaining,
    readingContextRequested: false,
    readingBoundariesRequested: false,
    readingOrders: [],
    connectedThreads: [],
    onShowContext: vi.fn(),
    onShowBoundaries: vi.fn(),
    readingOrdersIsLoading: false,
    readingOrdersError: null,
    connectedThreadsIsLoading: false,
    connectedThreadsError: null,
    ...overrides,
  }
}

function ratingView(overrides: Partial<RatingViewData> = {}) {
  return (
    <MemoryRouter>
      <ToastProvider>
        <RatingView data={makeRatingViewData(overrides)} />
      </ToastProvider>
    </MemoryRouter>
  )
}

describe('RatingView desktop layout contract (#2711 revises #1943)', () => {
  it('uses a two-column grid without reserving a middle column for removed surfaces', () => {
    const { container } = render(ratingView())
    const grid = container.querySelector('[data-testid="rating-pillars-grid"]')
    expect(grid).not.toBeNull()
    expect(grid!.className).toContain('grid')
    expect(grid!.className).toContain('items-start')
    expect(grid!.className).toContain(ROLL_WORKSPACE_TRACKS)
    expect(grid!.className).not.toContain('xl:grid-cols-[repeat(auto-fit')
    expect(grid!.className).toContain('lg:max-w-4xl')
    // #2764: collapsed optional cards live inside the decision region.
    expect(screen.getByTestId('reading-order-button')).toBeInTheDocument()
    expect(screen.getByTestId('rating-region-reading-optional')).toBeInTheDocument()
  })

  it('keeps region cards content-sized instead of stretching to equal-height rows', () => {
    const { container } = render(ratingView())
    const grid = container.querySelector('[data-testid="rating-pillars-grid"]')
    expect(grid!.className).toContain('items-start')
    for (const testId of ['rating-region-comic', 'rating-region-decision']) {
      expect(container.querySelector(`[data-testid="${testId}"]`)!.className).toContain('min-w-0')
    }
  })

  it('avoids fixed grid-row/grid-column placement that reserves holes when regions shrink', () => {
    const { container } = render(ratingView())
    const grid = container.querySelector<HTMLElement>('[data-testid="rating-pillars-grid"]')
    expect(grid).not.toBeNull()
    const cells = Array.from(grid!.querySelectorAll<HTMLDivElement>(':scope > div'))
    expect(cells.length).toBe(2)
    for (const cell of cells) {
      expect(cell.className).not.toMatch(/\b(?:md:|xl:)?(?:col-start|row-start|col-end|row-end|row-span)-\d+\b/)
      expect(cell.className).not.toContain('md:row-span-2')
    }
  })

  it('stacks the decision card and optional cards in the decision region', () => {
    const { container } = render(ratingView({ readerContext: populatedReaderContext }))
    const decisionRegion = container.querySelector<HTMLElement>('[data-testid="rating-region-decision"]')
    const decisionCard = container.querySelector<HTMLElement>('[data-testid="decision-card"]')
    const optionalCards = container.querySelector<HTMLElement>('[data-testid="rating-region-reading-optional"]')
    expect(decisionRegion).not.toBeNull()
    expect(decisionCard).not.toBeNull()
    expect(optionalCards).not.toBeNull()
    expect(decisionRegion!.contains(decisionCard)).toBe(true)
    expect(decisionRegion!.contains(optionalCards)).toBe(true)
    expect(decisionCard!.className).not.toContain('xl:col-span-full')
  })

  it('renders collapsed optional cards without expanded pillar content - rating form follows comic region directly', () => {
    const { container } = render(ratingView())
    expect(screen.getByTestId('reading-order-button')).toBeInTheDocument()
    expect(screen.queryByTestId('rating-region-reading-context')).not.toBeInTheDocument()
    expect(screen.queryByText('Your Context')).not.toBeInTheDocument()
    const grid = container.querySelector('[data-testid="rating-pillars-grid"]')
    const text = grid!.textContent ?? ''
    // Comic region (first column) contains the thread title "Saga"
    expect(text.indexOf('Saga')).toBeGreaterThan(-1)
    expect(text.indexOf('Your rating')).toBeGreaterThan(-1)
    expect(text.indexOf('Saga')).toBeLessThan(text.indexOf('Your rating'))
    expect(text).not.toMatch(/\b0[123]\b/)
    expect(text).toContain('Reading order')
    expect(text).not.toContain('Why this?')
  })

  it('contains collapsed optional cards but no Why this? even with populated props', () => {
    // SAFETY: the reader-context fixture supplies only the fields the rating panel reads
    const { container } = render(ratingView({ readerContext: { issue_id: 100, series: { identity_source: 'comicvine', canonical_series_id: 's1', series_name: 'Saga', average_rating: 4, ratings_count: 1, previous_issue: null, recent_ratings: [], highest_rating: 5, lowest_rating: 1 }, crossovers: [], local_chain: { issues: [], edges: [] } } as any }))
    expect(screen.queryByText('Why this?')).not.toBeInTheDocument()
    expect(screen.getByTestId('reading-order-button')).toBeInTheDocument()
    expect(screen.queryByTestId('reading-context-content')).not.toBeInTheDocument()
    expect(container.querySelector('[data-testid="rating-pillars-grid"]')!.className).toContain(ROLL_WORKSPACE_TRACKS)
  })
})

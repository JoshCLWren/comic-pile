import { affinityInsufficientHistory } from './affinityFixtures'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import { RatingView } from '../pages/RollPage/components/RatingView'
import {
  ROLL_WORKSPACE_MAX_WIDTH,
  ROLL_WORKSPACE_TRACKS,
} from '../pages/RollPage/workspaceLayout'
import { hasNoGridColsArbitraryComma } from '../../eslint-rules/grid-cols-comma-guard'
import { ToastProvider } from '../contexts/ToastProvider'
import type { RatingViewData } from '../pages/RollPage/useRatingView'
import type { RatingThread } from '../pages/RollPage/types'
import type { ReaderContextResponse } from '../types'

let transport: ReadingListTransport
let servedIntelligence: ComicVineIssueIntelligence | null

beforeEach(() => {
  servedIntelligence = null
  transport = installReadingListTransport({
    'GET /api/v2/issues/100/affinity': () => ({ data: affinityInsufficientHistory(100) }),
    'GET /api/v2/issues/100/comicvine': () => ({ data: servedIntelligence }),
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
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/issues/100': () => ({
      data: { target_type: 'Issue', target_id: 100, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/1': () => ({
      data: { target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  })
})

function makeRatingViewData(overrides: Partial<RatingViewData> = {}): RatingViewData {
  return {
    activeRatingThread: {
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
    },
    currentDie: 6,
    rolledResult: 3,
    rating: 3.0,
    predictedDie: 8,
    errorMessage: '',
    rateIsPending: false,
    snoozeIsPending: false,
    onUpdateRating: vi.fn(),
    onSubmitRating: vi.fn(),
    onSnooze: vi.fn(),
    onCancel: vi.fn(),
    onRefreshThread: vi.fn(),
    readerContext: null,
    isReaderContextLoading: false,
    readerContextError: null,
    ratingViewTopRef: null,
    issuesRemaining: 5,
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

function richReaderContext(): ReaderContextResponse {
  return {
    issue_id: 100,
    series: {
      identity_source: 'comicvine',
      canonical_series_id: 'series-1',
      series_name: 'Saga',
      average_rating: 4.2,
      ratings_count: 12,
      previous_issue: { issue_id: 99, issue_number: '2', rating: 4.0 },
      recent_ratings: [{ issue_id: 99, issue_number: '2', rating: 4.0 }],
      highest_rating: 5.0,
      lowest_rating: 2.0,
    },
    crossovers: [
      {
        id: 500,
        name: 'StoryArc 1',
        applies_to_current_issue: true,
        membership_kind: 'issue',
        next_member: null,
        average_rating: 4.0,
        ratings_count: 3,
        read_count: 2,
      },
    ],
    local_chain: {
      issues: [
        { issue_id: 99, issue_number: '2', position: 1, status: 'read', relation: 'previous', rating: 4.0, crossover_memberships: [] },
        { issue_id: 100, issue_number: '3', position: 2, status: 'unread', relation: 'current', rating: null, crossover_memberships: [{ id: 500, name: 'StoryArc 1' }] },
        { issue_id: 101, issue_number: '4', position: 3, status: 'unread', relation: 'next', rating: null, crossover_memberships: [] },
      ],
      edges: [
        {
          id: 1,
          kind: 'dependency',
          source_issue_id: 99,
          target_issue_id: 100,
          source_thread_id: null,
          target_thread_id: null,
          source_label: '#2',
          target_label: '#3',
          source_status: 'read',
          target_status: 'unread',
          note: null,
          explanation: 'Finish the previous issue first.',
        },
      ],
    },
  }
}

function gridChildren(container: HTMLElement) {
  const grid = container.querySelector('[data-testid="rating-pillars-grid"]')
  return { grid, cells: Array.from(grid!.querySelectorAll<HTMLElement>(':scope > div')) }
}

describe('RatingView desktop layout respects state instead of reserving fixed coordinates (#2711 revises #1943)', () => {
  it('packs regions without fixed coordinates and reserves no middle column', () => {
    const { container } = render(ratingView({ readerContext: richReaderContext() }))
    const { grid, cells } = gridChildren(container)
    expect(grid).not.toBeNull()
    expect(grid!.className).toContain('grid')
    expect(grid!.className).toContain('items-start')
    // #2990 bounds both the desktop shell and decision track; #2992
    // verifies the rendered content gap across wide viewports.
    expect(grid!.className).toContain('lg:max-w-4xl')
    expect(grid!.className).toContain('lg:mx-auto')
    expect(hasNoGridColsArbitraryComma(grid!.className)).toBe(true)
    expect(grid!.className).not.toContain('xl:grid-cols-[repeat(auto-fit')
    // #2712: the workspace geometry is owned once, so the header chrome that
    // frames it cannot drift onto a different shell or a different
    // Comic/Decision division.
    expect(grid!.className).toContain(ROLL_WORKSPACE_MAX_WIDTH)
    expect(grid!.className).toContain(ROLL_WORKSPACE_TRACKS)

    // After #2711, only Comic and the decision region remain (2 cells)
    expect(cells.length).toBe(2)

    expect(cells[0].dataset.testid).toBe('rating-region-comic')
    expect(cells[1].dataset.testid).toBe('rating-region-decision')
    // #2764: the optional cards live inside the decision region, not as grid peers.
    expect(screen.getByTestId('rating-region-reading-optional')).toBeInTheDocument()
    expect(screen.queryByText('Why this?')).not.toBeInTheDocument()
    expect(screen.getByTestId('reading-context-button')).toBeInTheDocument()
    expect(screen.getByTestId('reading-boundaries-button')).toBeInTheDocument()

    for (const cell of cells) {
      expect(cell.className).not.toMatch(/\b(?:md:|xl:)?(?:col-start|row-start|col-end|row-end|row-span)-\d+\b/)
      expect(cell.className).not.toMatch(/grid-cols-\d+/)
    }
  })

  it('gives every region a min-w-0 wrapper so content packs without overflow', () => {
    const { container } = render(ratingView({ readerContext: richReaderContext() }))
    expect(container.querySelector('[data-testid="rating-region-comic"]')!.className).toContain('min-w-0')
    expect(container.querySelector('[data-testid="rating-region-decision"]')!.className).toContain('min-w-0')
    expect(container.querySelector('[data-testid="rating-region-reading-optional"]')!.className).toContain('min-w-0')
  })

  it('stacks the decision card and optional cards in the decision region', () => {
    const { container } = render(ratingView({ readerContext: richReaderContext() }))
    const decisionRegion = container.querySelector<HTMLElement>('[data-testid="rating-region-decision"]')
    const decisionCard = container.querySelector<HTMLElement>('[data-testid="decision-card"]')
    const optionalCards = container.querySelector<HTMLElement>('[data-testid="rating-region-reading-optional"]')
    expect(decisionRegion).not.toBeNull()
    expect(decisionCard).not.toBeNull()
    expect(optionalCards).not.toBeNull()
    expect(decisionRegion!.contains(decisionCard)).toBe(true)
    expect(decisionRegion!.contains(optionalCards)).toBe(true)
    expect(optionalCards!.contains(container.querySelector('[data-testid="reading-context-card"]'))).toBe(true)
    expect(optionalCards!.contains(container.querySelector('[data-testid="reading-boundaries-card"]'))).toBe(true)
    expect(decisionCard!.className).not.toContain('xl:col-span-full')
    expect(container.querySelector('[data-testid="rating-actions"]')).not.toBeNull()
  })

  it('caps a heavy cover to a viewport-relative budget so actions stay above the fold', () => {
    servedIntelligence = {
      comicvine_issue_id: '12345',
      comicvine_url: null,
      series_name: 'Saga',
      series_id: 1,
      issue_number: '3',
      name: 'The Pretending Town',
      description: null,
      image_url: 'data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciLz4=',
      cover_date: '2020-01-01',
      store_date: null,
      creators: [],
      story_arcs: [],
      metadata_status: 'complete',
    }
    const { container } = render(ratingView())
    const comicRegion = container.querySelector('[data-testid="rating-region-comic"]')
    const cover = container.querySelector('[data-testid="comic-cover"]')
    const decisionRegion = container.querySelector('[data-testid="rating-region-decision"]')
    const actions = container.querySelector('[data-testid="rating-actions"]')
    expect(comicRegion).not.toBeNull()
    expect(cover).not.toBeNull()
    expect(decisionRegion).not.toBeNull()
    expect(actions).not.toBeNull()
    expect(comicRegion!.contains(cover)).toBe(true)
    expect(decisionRegion!.contains(actions)).toBe(true)
    const aspectRatioAttr = cover!.getAttribute('data-cover-aspect-ratio')
    const heightCapAttr = cover!.getAttribute('data-cover-height-cap-vh')
    const widthCapAttr = cover!.getAttribute('data-cover-width-cap-vh')
    const aspectRatio = Number(aspectRatioAttr)
    const heightCap = Number(heightCapAttr)
    const widthCap = Number(widthCapAttr)
    expect(Number.isFinite(aspectRatio)).toBe(true)
    expect(aspectRatio).toBeGreaterThan(0)
    expect(heightCap).toBe(45)
    expect(Number.isFinite(widthCap)).toBe(true)
    expect(widthCap).toBeGreaterThan(0)
    expect(widthCap).toBeCloseTo(heightCap * aspectRatio)
    expect(cover!.className).not.toContain('max-h-')
  })
})

describe('RatingView optional reading cards restored (#2764)', () => {
  it('contains collapsed Reading Context and Reading Boundaries cards but no Why this?', () => {
    render(ratingView())
    expect(screen.queryByText('Why this?')).not.toBeInTheDocument()
    expect(screen.queryByTestId('context-disclosure')).not.toBeInTheDocument()
    expect(screen.getByTestId('reading-context-button')).toBeInTheDocument()
    expect(screen.getByTestId('reading-boundaries-button')).toBeInTheDocument()
    expect(screen.getByTestId('rating-region-reading-optional')).toBeInTheDocument()
    expect(screen.queryByTestId('reading-context-content')).not.toBeInTheDocument()
    expect(screen.queryByTestId('reading-boundaries-content')).not.toBeInTheDocument()
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  servedIntelligence = null
  expect(unhandled).toEqual([])
})

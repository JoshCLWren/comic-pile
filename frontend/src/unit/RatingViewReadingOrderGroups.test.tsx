import { affinityInsufficientHistory } from './affinityFixtures'
import { render, screen } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { ReactElement, ReactNode } from 'react'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import { createRouterHarness } from './routerTestHarness'
import { RatingView } from '../pages/RollPage/components/RatingView'
import type { RatingViewData } from '../pages/RollPage/useRatingView'
import { issueCardsApi } from '../services/issueCardsApi'
vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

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

const toast = createToastSpy()

function ToastWrapper({ children }: { children: ReactNode }) {
  return <ToastContextSpy value={toast}>{children}</ToastContextSpy>
}

function renderWithToast(ui: ReactElement) {
  return render(ui, { wrapper: ToastWrapper })
}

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
    rating: 4,
    predictedDie: 4,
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

function renderRatingView(overrides: Partial<RatingViewData> = {}) {
  const { wrapper: RouterWrapper } = createRouterHarness();
  return renderWithToast(
    <RouterWrapper>
      <RatingView data={makeRatingViewData(overrides)} />
    </RouterWrapper>,
  )
}

describe('RatingView crossovers behind the optional context card (#2764)', () => {
  it('keeps crossover chrome collapsed behind Show context until it is opened', () => {
    renderRatingView({
      activeRatingThread: {
        id: 42,
        title: 'Silver Surfer',
        issues_remaining: 3,
        total_issues: 6,
        issue_number: '3',
        next_issue_number: '4',
        reading_progress: 'in_progress',
        queue_position: 0,
        issue_id: 100,
        next_issue_id: 101,
      },
    })

    expect(screen.getByTestId('reading-context-button')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Crossovers' })).not.toBeInTheDocument()
    expect(screen.queryByText('Cosmic bridge')).not.toBeInTheDocument()
    expect(screen.getByTestId('rating-region-reading-optional')).toBeInTheDocument()
    expect(screen.queryByTestId('reading-context-content')).not.toBeInTheDocument()
  })

  it('does not show crossover chrome without an active thread', () => {
    renderRatingView({ activeRatingThread: null })

    expect(screen.queryByRole('heading', { name: 'Crossovers' })).not.toBeInTheDocument()
  })
})

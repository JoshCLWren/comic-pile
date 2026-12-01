/**
 * Issue #6035: creator exploration uses real scoped data for its cover strip
 * and an accessible, aligned comparison matrix. No fabricated art or metrics.
 */
import { render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CreatorDetailPage from '../pages/CreatorDetailPage'
import CreatorComparisonPage from '../pages/CreatorComparisonPage'
import { useCreatorDetail } from '../hooks/useCreatorDetail'
import type { CreatorDetailState } from '../hooks/useCreatorDetail'
import { useCreatorComparison } from '../hooks/useCreatorComparison'
import type { CreatorComparisonResponse } from '../types/index'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'

vi.mock('../hooks/useCreatorDetail', () => ({ useCreatorDetail: vi.fn() }))
vi.mock('../hooks/useCreatorComparison', () => ({ useCreatorComparison: vi.fn() }))

const detailHook = vi.mocked(useCreatorDetail)
const comparisonHook = vi.mocked(useCreatorComparison)
const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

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

function detailState(): CreatorDetailState {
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
    roleStats: [],
    ratingDistribution: null,
    insights: null,
    seriesGroups: [],
    seriesGroupsTotal: 0,
    seriesGroupsComplete: true,
    headlineRoles: ['writer'],
    ratedIssues: [{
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
    readUnratedIssues: [],
    upcomingIssues: [],
    isPending: false,
    isFetchingMore: false,
    isError: false,
    error: null,
    hasMore: false,
    loadMore: vi.fn(),
    refetch: vi.fn(),
  }
}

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
  vi.clearAllMocks()
  fetchCards.mockReset()
  detailHook.mockReturnValue(detailState())
  comparisonHook.mockReturnValue({
    data: undefined,
    isPending: false,
    isError: false,
    error: null,
  })
})

describe('Night Shift creator detail cover strip (#6035)', () => {
  it('renders real owned art from the single bounded card batch', async () => {
    fetchCards.mockResolvedValue([COVERED_CARD])
    renderDetail()

    const strip = await screen.findByTestId('creator-cover-strip')
    await waitFor(() => expect(fetchCards).toHaveBeenCalledWith([11]))
    expect(within(strip).getByRole('img', { name: 'Cover for Saga #1' })).toHaveAttribute(
      'src',
      'https://comicvine.gamespot.com/a/uploads/scale_small/saga1.jpg',
    )
    expect(screen.getByText(/personal ratings from your own reading history/i)).toBeInTheDocument()
  })

  it('omits the strip instead of inventing art when no real cover exists', async () => {
    fetchCards.mockResolvedValue([])
    renderDetail()
    await waitFor(() => expect(fetchCards).toHaveBeenCalledWith([11]))
    expect(screen.queryByTestId('creator-cover-strip')).not.toBeInTheDocument()
  })
})

describe('Night Shift creator comparison matrix (#6035)', () => {
  it('exposes aligned, labelled personal metrics from the scoped projection', async () => {
    comparisonHook.mockReturnValue({
      data: comparisonResponse(),
      isPending: false,
      isError: false,
      error: null,
    })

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

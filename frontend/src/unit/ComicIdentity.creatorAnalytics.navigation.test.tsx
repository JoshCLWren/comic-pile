import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactElement, ReactNode } from 'react'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import { comicVineApi } from '../services/api-comicvine'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import { creatorsApi } from '../services/creatorsApi'
import { creatorsApi as creatorsDetailApi } from '../services/api-creators'
import { creatorTeamChemistryApi } from '../services/creatorTeamChemistryApi'
import { issueCardsApi } from '../services/issueCardsApi'
import { ComicIdentity } from '../pages/RollPage/components/ComicIdentity'
import { queryClient } from '../query/queryClient'

const toast = createToastSpy()

function ToastWrapper({ children }: { children: ReactNode }) {
  return <ToastContextSpy value={toast}>{children}</ToastContextSpy>
}

function renderWithToast(ui: ReactElement) {
  return render(ui, { wrapper: ToastWrapper })
}

vi.mock('../services/api-comicvine', async () => {
  const actual = await vi.importActual<typeof import('../services/api-comicvine')>('../services/api-comicvine')
  return { ...actual, comicVineApi: { getIssueIntelligence: vi.fn(), importIssue: vi.fn() } }
})
vi.mock('../services/creatorsApi', () => ({
  creatorsApi: { getSummaries: vi.fn() },
}))
vi.mock('../services/api-creators', () => ({
  creatorsApi: { getDetail: vi.fn(), getList: vi.fn(), getSeriesIssues: vi.fn() },
}))
vi.mock('../services/creatorTeamChemistryApi', () => ({
  creatorTeamChemistryApi: { getChemistry: vi.fn() },
}))
vi.mock('../services/issueCardsApi', () => ({
  issueCardsApi: { fetchCards: vi.fn().mockResolvedValue([]) },
}))
vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: { list: vi.fn().mockResolvedValue({ reading_orders: [] }) },
}))
const getIntelligence = vi.mocked(comicVineApi.getIssueIntelligence)
const getSummaries = vi.mocked(creatorsApi.getSummaries)
const getDetail = vi.mocked(creatorsDetailApi.getDetail)
const getChemistry = vi.mocked(creatorTeamChemistryApi.getChemistry)
const getCards = vi.mocked(issueCardsApi.fetchCards)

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

function summariesResponse(
  summaries: Record<string, { display_name: string; average_rating: number | null; ratings_count: number; upcoming_count: number; normalized_roles?: string[] }>,
  coverage: Partial<{
    ratings_complete: boolean
    upcoming_complete: boolean
    rated_issues_total: number
    rated_issues_with_creator_metadata: number
    read_unrated_complete: boolean
    read_unrated_issues_total: number
    read_unrated_issues_with_creator_metadata: number
    unread_issues_total: number
    unread_issues_with_creator_metadata: number
  }> = {},
) {
  const normalized: Record<string, { canonical_creator_key: string; display_name: string; normalized_roles: string[]; average_rating: number | null; ratings_count: number; read_unrated_count: number; upcoming_count: number }> = {}
  for (const [key, value] of Object.entries(summaries)) {
    normalized[key] = {
      canonical_creator_key: key,
      display_name: value.display_name,
      normalized_roles: value.normalized_roles ?? [],
      average_rating: value.average_rating,
      ratings_count: value.ratings_count,
      read_unrated_count: 0,
      upcoming_count: value.upcoming_count,
    }
  }
  return {
    summaries: normalized,
    coverage: {
      rated_issues_total: 10,
      rated_issues_with_creator_metadata: coverage.ratings_complete === false ? 5 : 10,
      ratings_complete: coverage.ratings_complete ?? true,
      read_unrated_issues_total: 0,
      read_unrated_issues_with_creator_metadata: 0,
      read_unrated_complete: true,
      unread_issues_total: 10,
      unread_issues_with_creator_metadata: coverage.upcoming_complete === false ? 5 : 10,
      upcoming_complete: coverage.upcoming_complete ?? true,
      ...coverage,
    },
  } satisfies Awaited<ReturnType<typeof creatorsApi.getSummaries>>
}

describe('ComicIdentity creator analytics navigation & expansion (issue #2029)', () => {
  beforeEach(() => {
    getIntelligence.mockReset()
    getSummaries.mockReset()
    getDetail.mockReset()
    getChemistry.mockReset()
    getCards.mockReset()
    getCards.mockResolvedValue([])
    queryClient.clear()
  })

  function renderIdentity(issueId = 1) {
    return renderWithToast(
      <MemoryRouter>
        <QueryClientProvider client={queryClient}>
          <ComicIdentity issueId={issueId} />
        </QueryClientProvider>
      </MemoryRouter>,
    )
  }

  it('links stable creator names to creator detail and shows read-unrated counts', async () => {
    getIntelligence.mockResolvedValue(baseIntelligence({
      creators: [{ creator_id: 700, name: 'Linked Creator', roles: ['writer'] }],
    }))
    getSummaries.mockResolvedValue({
      summaries: {
        'creator:700': {
          canonical_creator_key: 'creator:700',
          display_name: 'Linked Creator',
          normalized_roles: ['writer'],
          average_rating: 4.0,
          ratings_count: 2,
          read_unrated_count: 3,
          upcoming_count: 1,
        },
      },
      coverage: {
        rated_issues_total: 2,
        rated_issues_with_creator_metadata: 2,
        ratings_complete: true,
        read_unrated_issues_total: 3,
        read_unrated_issues_with_creator_metadata: 3,
        read_unrated_complete: true,
        unread_issues_total: 1,
        unread_issues_with_creator_metadata: 1,
        upcoming_complete: true,
      },
    })

    renderIdentity()
    const link = await screen.findByRole('link', { name: 'View creator Linked Creator' })
    expect(link).toHaveAttribute('href', '/creators/creator%3A700')
    expect(screen.getByText('3 read, unrated')).toBeInTheDocument()
  })

  it('loads highest-rated other comics on demand, excludes current issue, and uses bounded detail fetch', async () => {
    const user = userEvent.setup()
    getIntelligence.mockResolvedValue(baseIntelligence({
      comicvine_issue_id: '999',
      creators: [{ creator_id: 800, name: 'Top Rated', roles: ['writer'] }],
    }))
    getSummaries.mockResolvedValue(summariesResponse({
      'creator:800': { display_name: 'Top Rated', average_rating: 4.5, ratings_count: 4, upcoming_count: 0 },
    }))
    getDetail.mockResolvedValue({
      summary: { canonical_creator_key: 'creator:800', display_name: 'Top Rated', normalized_roles: ['writer'], average_rating: 4.5, ratings_count: 4, read_unrated_count: 0, upcoming_count: 0 },
      coverage: { rated_issues_total: 4, rated_issues_with_creator_metadata: 4, ratings_complete: true, read_unrated_issues_total: 0, read_unrated_issues_with_creator_metadata: 0, read_unrated_complete: true, unread_issues_total: 0, unread_issues_with_creator_metadata: 0, upcoming_complete: true },
      role_stats: [],
      series_groups: [],
      series_groups_total: 0,
      series_groups_complete: true,
      rated_issues: [],
      rated_population_scope: 'headline_roles_only',
      headline_roles: ['writer'],
      read_unrated_issues: [],
      upcoming_issues: [],
      next_cursor: null,
      rating_distribution: null,
      insights: {
        min_series_sample: 3,
        series_sample_met: false,
        series_message: null,
        excluded_incomplete_series_count: 0,
        individual_issue_limit: 6,
        individual_issues_combined: true,
        strongest_series: null,
        weakest_series: null,
        most_rated_series: null,
        highest_rated_issues: [
          { issue_id: 1, issue_number: '1', thread_id: 10, thread_title: 'Current Series', effective_rating: 5.0, roles: ['writer'], sort_key: '1' },
          { issue_id: 2, issue_number: '2', thread_id: 10, thread_title: 'Other Series A', effective_rating: 4.5, roles: ['writer'], sort_key: '2' },
          { issue_id: 3, issue_number: '7', thread_id: 11, thread_title: 'Other Series B', effective_rating: 4.0, roles: ['writer'], sort_key: '3' },
        ],
        lowest_rated_issues: [],
      },
    } as never)
    getCards.mockResolvedValue([
      { issue_id: 2, thread_id: 10, thread_title: 'Other Series A', issue_number: '2', status: 'read', rating: 4.5, cover_image_url: 'https://example.test/c2.jpg' },
      { issue_id: 3, thread_id: 11, thread_title: 'Other Series B', issue_number: '7', status: 'read', rating: 4.0, cover_image_url: 'https://example.test/c3.jpg' },
    ] as never)

    renderIdentity(1)
    await screen.findByText('Top Rated')
    expect(getDetail).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Show other comics rated by Top Rated' }))

    await waitFor(() => expect(getDetail).toHaveBeenCalledWith('creator:800', { limit: 1 }))
    await waitFor(() => expect(screen.getByText(/Other Series B/)).toBeInTheDocument())
    expect(screen.queryByText('Current Series')).not.toBeInTheDocument() // current issue excluded
    expect(screen.getByLabelText('Rated 4.5 out of 5')).toBeInTheDocument()
    expect(screen.getAllByRole('link', { name: 'Open details' })[0]).toHaveAttribute('href', '/thread/10?issue=2#issue-2')
    expect(getCards).toHaveBeenCalled()
  })

  it('shows qualifying team chemistry on demand for creators on the selected comic', async () => {
    const user = userEvent.setup()
    getIntelligence.mockResolvedValue(baseIntelligence({
      creators: [
        { creator_id: 900, name: 'Writer One', roles: ['writer'] },
        { creator_id: 901, name: 'Artist Two', roles: ['artist'] },
      ],
    }))
    getSummaries.mockResolvedValue(summariesResponse({
      'creator:900': { display_name: 'Writer One', average_rating: 4.0, ratings_count: 3, upcoming_count: 0 },
      'creator:901': { display_name: 'Artist Two', average_rating: 3.5, ratings_count: 2, upcoming_count: 0 },
    }))
    getChemistry.mockResolvedValue({
      pairs: [
        {
          pair_key: 'creator:900|creator:901',
          creators: [
            { canonical_creator_key: 'creator:900', display_name: 'Writer One' },
            { canonical_creator_key: 'creator:901', display_name: 'Artist Two' },
          ],
          shared_rated_issue_count: 4,
          shared_average_rating: 4.25,
          shared_median_rating: 4.0,
          shared_rating_distribution: {},
          shared_series: [],
          shared_issue_refs: [],
          max_shared_issue_refs: 10,
        },
        {
          pair_key: 'creator:900|creator:999',
          creators: [
            { canonical_creator_key: 'creator:900', display_name: 'Writer One' },
            { canonical_creator_key: 'creator:999', display_name: 'Other' },
          ],
          shared_rated_issue_count: 10,
          shared_average_rating: 5.0,
          shared_median_rating: 5.0,
          shared_rating_distribution: {},
          shared_series: [],
          shared_issue_refs: [],
          max_shared_issue_refs: 10,
        },
      ],
      pairs_total: 2,
      min_shared_team_sample: 3,
      max_ranked_pairs: 25,
      coverage: null,
    } as never)

    renderIdentity()
    await screen.findByText('Writer One')
    expect(getChemistry).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Show collaboration on this issue' }))
    await waitFor(() => expect(getChemistry).toHaveBeenCalledTimes(1))
    expect(await screen.findByText('Writer One + Artist Two')).toBeInTheDocument()
    expect(screen.getByText(/4.25 avg/)).toBeInTheDocument()
    expect(screen.getByText(/4 shared rated issues/)).toBeInTheDocument()
    expect(screen.queryByText('Writer One + Other')).not.toBeInTheDocument()
  })
})
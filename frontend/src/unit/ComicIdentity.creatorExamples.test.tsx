import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { comicVineApi } from '../services/api-comicvine'
import { creatorsApi } from '../services/creatorsApi'
import { creatorsApi as creatorsDetailApi } from '../services/api-creators'
import { creatorTeamChemistryApi } from '../services/creatorTeamChemistryApi'
import { issueCardsApi } from '../services/issueCardsApi'
import {
  baseIntelligence,
  renderComicIdentity,
  resetAnalyticsQueryCache,
  summariesResponse,
} from './comicIdentityAnalyticsHarness'

/**
 * On-demand creator examples and collaboration analytics on the selected Roll
 * comic (issue #5998). The summary metrics themselves stay covered by
 * `ComicIdentity.creatorAnalytics.test.tsx`; this spec owns the expanded
 * highest-rated examples and the shared team-chemistry insight.
 */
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

describe('ComicIdentity on-demand creator examples and collaboration (issue #5998)', () => {
  beforeEach(() => {
    getIntelligence.mockReset()
    getSummaries.mockReset()
    getDetail.mockReset()
    getChemistry.mockReset()
    getCards.mockReset()
    getCards.mockResolvedValue([])
    resetAnalyticsQueryCache()
  })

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

    renderComicIdentity()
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
    // SAFETY: the detail fixture supplies every field the examples expansion reads (summary, coverage, insights.highest_rated_issues); the CreatorDetailResponse fields this test does not exercise are intentionally omitted.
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
    // SAFETY: the card batch fixture supplies only the fields the example rows read (issue_id, thread_id, thread_title, issue_number, status, rating, cover_image_url); other IssueCard fields are not asserted by this test.
    getCards.mockResolvedValue([
      { issue_id: 2, thread_id: 10, thread_title: 'Other Series A', issue_number: '2', status: 'read', rating: 4.5, cover_image_url: 'https://example.test/c2.jpg' },
      { issue_id: 3, thread_id: 11, thread_title: 'Other Series B', issue_number: '7', status: 'read', rating: 4.0, cover_image_url: 'https://example.test/c3.jpg' },
    ] as never)

    renderComicIdentity(1)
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
    // SAFETY: the chemistry fixture supplies the ranked-pair fields the collaboration panel reads; the team-chemistry response's other collections are not exercised by this test.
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

    renderComicIdentity()
    await screen.findByText('Writer One')
    expect(getChemistry).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Show collaboration on this issue' }))
    await waitFor(() => expect(getChemistry).toHaveBeenCalledTimes(1))
    expect(await screen.findByText('Writer One + Artist Two')).toBeInTheDocument()
    expect(screen.getByText(/4.25 avg/)).toBeInTheDocument()
    expect(screen.getByText(/4 shared rated issues/)).toBeInTheDocument()
    expect(screen.queryByText('Writer One + Other')).not.toBeInTheDocument()
  })

  it('omits collaboration instead of claiming an unsupported association below the minimum sample', async () => {
    const user = userEvent.setup()
    getIntelligence.mockResolvedValue(baseIntelligence({
      creators: [
        { creator_id: 900, name: 'Writer One', roles: ['writer'] },
        { creator_id: 901, name: 'Artist Two', roles: ['artist'] },
      ],
    }))
    getSummaries.mockResolvedValue(summariesResponse({
      'creator:900': { display_name: 'Writer One', average_rating: 4.0, ratings_count: 1, upcoming_count: 0 },
      'creator:901': { display_name: 'Artist Two', average_rating: 3.5, ratings_count: 1, upcoming_count: 0 },
    }))
    // SAFETY: the chemistry fixture supplies the ranked-pair fields the collaboration panel reads; the team-chemistry response's other collections are not exercised by this test.
    getChemistry.mockResolvedValue({
      pairs: [
        {
          // Only one shared rated issue: below the existing minimum shared
          // sample, so the panel must not claim a qualifying association.
          pair_key: 'creator:900|creator:901',
          creators: [
            { canonical_creator_key: 'creator:900', display_name: 'Writer One' },
            { canonical_creator_key: 'creator:901', display_name: 'Artist Two' },
          ],
          shared_rated_issue_count: 1,
          shared_average_rating: 4.0,
          shared_median_rating: 4.0,
          shared_rating_distribution: {},
          shared_series: [],
          shared_issue_refs: [],
          max_shared_issue_refs: 10,
        },
      ],
      pairs_total: 1,
      min_shared_team_sample: 3,
      max_ranked_pairs: 25,
      coverage: null,
    } as never)

    renderComicIdentity()
    await screen.findByText('Writer One')
    await user.click(screen.getByRole('button', { name: 'Show collaboration on this issue' }))

    await waitFor(() => expect(getChemistry).toHaveBeenCalledTimes(1))
    expect(await screen.findByText('No qualifying shared rating history for this pairing yet.')).toBeInTheDocument()
    expect(screen.queryByText('Writer One + Artist Two')).not.toBeInTheDocument()
    // The primary workflow stays usable while collaboration has no sample.
    const writerRow = screen.getAllByTestId('creator-row').find((row) => row.textContent?.includes('Writer One'))
    expect(writerRow).toBeTruthy()
    expect(within(writerRow!).getByText('1 rated')).toBeInTheDocument()
  })

  it('keeps creator names usable when the example expansion request fails', async () => {
    const user = userEvent.setup()
    getIntelligence.mockResolvedValue(baseIntelligence({
      creators: [{ creator_id: 800, name: 'Top Rated', roles: ['writer'] }],
    }))
    getSummaries.mockResolvedValue(summariesResponse({
      'creator:800': { display_name: 'Top Rated', average_rating: 4.5, ratings_count: 4, upcoming_count: 0 },
    }))
    getDetail.mockRejectedValue(new Error('network failure'))

    renderComicIdentity(1)
    await screen.findByText('Top Rated')
    await user.click(screen.getByRole('button', { name: 'Show other comics rated by Top Rated' }))

    await waitFor(() => expect(getDetail).toHaveBeenCalledWith('creator:800', { limit: 1 }))
    // TanStack retries the failed example fetch before surfacing the error state.
    expect(await screen.findByText('Could not load examples.', {}, { timeout: 15000 })).toBeInTheDocument()
    // Summary metrics and the primary workflow remain intact.
    expect(screen.getByLabelText(/Average rating 4\.5 out of 5 from 4 ratings/)).toBeInTheDocument()
  })
})
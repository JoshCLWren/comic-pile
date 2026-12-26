import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import type { PropsWithChildren } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useCreatorDetail } from '../hooks/useCreatorDetail'
import { creatorsApi as realCreatorsApi } from '../services/api-creators'
import type { CreatorDetailResponse } from '../services/api-creators'

const getDetail = vi.fn<typeof realCreatorsApi.getDetail>()
const detailApi: Pick<typeof realCreatorsApi, 'getDetail'> = { getDetail }

function createWrapper() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return function Wrapper({ children }: PropsWithChildren) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

/** Drain promise continuations instead of sleeping (#7152); a disabled query never schedules work. */
async function drainSettledWork(rounds = 10): Promise<void> {
  for (let round = 0; round < rounds; round += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

function makePage(overrides: Partial<CreatorDetailResponse> = {}): CreatorDetailResponse {
  return {
    summary: {
      canonical_creator_key: 'creator:7',
      display_name: 'Test Creator',
      normalized_roles: ['writer'],
      average_rating: 4.5,
      ratings_count: 2,
      read_unrated_count: 1,
      upcoming_count: 3,
    },
    coverage: {
      rated_issues_total: 2,
      rated_issues_with_creator_metadata: 2,
      ratings_complete: true,
      read_unrated_issues_total: 1,
      read_unrated_issues_with_creator_metadata: 1,
      read_unrated_complete: true,
      unread_issues_total: 3,
      unread_issues_with_creator_metadata: 3,
      upcoming_complete: true,
    },
    role_stats: [{ role: 'writer', issue_count: 6, rated_issue_count: 4, average_rating: 4.5 }],
    series_groups: [
      {
        series_key: 'thread:1',
        thread_id: 1,
        thread_title: 'Series A',
        rated_issue_count: 1,
        average_rating: 5,
        lowest_rating: 5,
        highest_rating: 5,
        roles: ['writer'],
        unread_issue_count: 0,
        read_unrated_issue_count: 0,
        metadata_complete: true,
        sort_key: '0001:Series A:thread:1',
        population_scope: 'all_verified_credits',
      },
    ],
    series_groups_total: 1,
    series_groups_complete: true,
    rated_issues: [
      {
        issue_id: 11,
        issue_number: '1',
        thread_id: 1,
        thread_title: 'Series A',
        status: 'read',
        roles: ['writer'],
        effective_rating: 5,
        rating_timestamp: '2026-01-02T00:00:00Z',
        sort_key: '11',
      },
    ],
    rated_population_scope: 'headline_roles_only',
    headline_roles: ['artist', 'colorist', 'inker', 'letterer', 'penciler', 'writer'],
    read_unrated_issues: [],
    upcoming_issues: [],
    next_cursor: null,
    rating_distribution: null,
    insights: null,
    ...overrides,
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  getDetail.mockResolvedValue(makePage())
})

describe('useCreatorDetail (bounded incremental loader)', () => {
  it('fetches one bounded page and exposes summary plus rows', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useCreatorDetail('creator:7', 50, detailApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))

    expect(getDetail).toHaveBeenCalledTimes(1)
    expect(getDetail).toHaveBeenCalledWith('creator:7', { limit: 50, cursor: '' })
    expect(result.current.summary?.display_name).toBe('Test Creator')
    expect(result.current.ratedIssues).toHaveLength(1)
    expect(result.current.seriesGroups).toHaveLength(1)
    expect(result.current.seriesGroupsTotal).toBe(1)
    expect(result.current.seriesGroupsComplete).toBe(true)
    expect(result.current.headlineRoles).toEqual([
      'artist',
      'colorist',
      'inker',
      'letterer',
      'penciler',
      'writer',
    ])
    expect(result.current.hasMore).toBe(false)
  })

  it('treats missing legacy series groups as empty and appends later groups', async () => {
    const legacyPage = makePage({ next_cursor: 'opaque-detail-key' })
    // Older wire responses omitted this field entirely.
    Reflect.deleteProperty(legacyPage, 'series_groups')
    getDetail.mockResolvedValueOnce(legacyPage).mockResolvedValueOnce(makePage())

    const { result } = renderHook(() => useCreatorDetail('creator:7', 50, detailApi), {
      wrapper: createWrapper(),
    })
    await waitFor(() => expect(result.current.hasMore).toBe(true))
    expect(result.current.seriesGroups).toEqual([])

    await result.current.loadMore()
    await waitFor(() => expect(result.current.hasMore).toBe(false))
    expect(result.current.seriesGroups.map((group) => group.series_key)).toEqual(['thread:1'])
  })

  it('does not fetch for a missing creator key', async () => {
    const wrapper = createWrapper()
    renderHook(() => useCreatorDetail(null, 50, detailApi), { wrapper })

    await drainSettledWork()
    expect(getDetail).not.toHaveBeenCalled()
  })

  it('appends later pages without erasing already rendered rows', async () => {
    const secondPage = makePage({
      rated_issues: [
        {
          issue_id: 12,
          issue_number: '2',
          thread_id: 1,
          thread_title: 'Series A',
          status: 'read',
          roles: ['writer'],
          effective_rating: 4,
          rating_timestamp: '2026-01-01T00:00:00Z',
          sort_key: '12',
        },
      ],
      next_cursor: null,
    rating_distribution: null,
    insights: null,
    })
    getDetail
      .mockResolvedValueOnce(makePage({ next_cursor: 'opaque-detail-key' }))
      .mockResolvedValueOnce(secondPage)

    const wrapper = createWrapper()
    const { result } = renderHook(() => useCreatorDetail('creator:7', 50, detailApi), { wrapper })

    await waitFor(() => expect(result.current.hasMore).toBe(true))
    expect(result.current.ratedIssues).toHaveLength(1)

    await result.current.loadMore()
    await waitFor(() => expect(result.current.ratedIssues).toHaveLength(2))
    expect(getDetail).toHaveBeenCalledTimes(2)
    expect(getDetail).toHaveBeenNthCalledWith(2, 'creator:7', { limit: 50, cursor: 'opaque-detail-key' })
    expect(result.current.ratedIssues.map((row) => row.issue_id)).toEqual([11, 12])
    expect(result.current.hasMore).toBe(false)
  })

  it('retains the first page after pagination fails and retries the same cursor', async () => {
    getDetail
      .mockResolvedValueOnce(makePage({ next_cursor: '50' }))
      .mockRejectedValueOnce(new Error('next page failed'))
      .mockResolvedValueOnce(makePage({ rated_issues: [] }))
    const { result } = renderHook(() => useCreatorDetail('creator:7', 50, detailApi), {
      wrapper: createWrapper(),
    })

    await waitFor(() => expect(result.current.hasMore).toBe(true))
    await result.current.loadMore()
    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.summary?.display_name).toBe('Test Creator')
    expect(result.current.ratedIssues.map((row) => row.issue_id)).toEqual([11])
    expect(result.current.hasMore).toBe(true)

    await result.current.loadMore()
    await waitFor(() => expect(result.current.isError).toBe(false))
    expect(getDetail).toHaveBeenNthCalledWith(3, 'creator:7', { limit: 50, offset: 50 })
    expect(result.current.ratedIssues.map((row) => row.issue_id)).toEqual([11])
  })

  it('does not show another creator while a new identity loads', async () => {
    getDetail
      .mockResolvedValueOnce(makePage())
      .mockImplementationOnce(() => new Promise<CreatorDetailResponse>(() => undefined))
    const { result, rerender } = renderHook(
      ({ key }) => useCreatorDetail(key, 50, detailApi),
      { initialProps: { key: 'creator:7' }, wrapper: createWrapper() },
    )
    await waitFor(() => expect(result.current.summary?.display_name).toBe('Test Creator'))

    rerender({ key: 'creator:8' })

    expect(result.current.isPending).toBe(true)
    expect(result.current.summary).toBeNull()
    expect(result.current.ratedIssues).toEqual([])
    await waitFor(() => expect(getDetail).toHaveBeenCalledWith('creator:8', { limit: 50, cursor: '' }))
  })

  it('surfaces fetch errors', async () => {
    getDetail.mockRejectedValue(new Error('boom'))
    const wrapper = createWrapper()
    const { result } = renderHook(() => useCreatorDetail('creator:7', 50, detailApi), { wrapper })

    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.error).toBeInstanceOf(Error)
  })

  it('no-ops loadMore when there is no next page', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useCreatorDetail('creator:7', 50, detailApi), { wrapper })

    await waitFor(() => expect(result.current.hasMore).toBe(false))
    await expect(result.current.loadMore()).resolves.toBeUndefined()
    expect(getDetail).toHaveBeenCalledTimes(1)
  })

  it('exposes a refetch that reloads the detail query', async () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useCreatorDetail('creator:7', 50, detailApi), { wrapper })

    await waitFor(() => expect(result.current.summary?.display_name).toBe('Test Creator'))
    result.current.refetch()
    await waitFor(() => expect(getDetail).toHaveBeenCalledTimes(2))
  })

  it('exposes first-page insights and defaults to null without them', async () => {
    getDetail.mockResolvedValue(
      makePage({
        insights: {
          min_series_sample: 3,
          series_sample_met: true,
          series_message: null,
          excluded_incomplete_series_count: 0,
          individual_issue_limit: 3,
          individual_issues_combined: false,
          strongest_series: {
            series_key: 'thread:1',
            thread_id: 1,
            thread_title: 'Series A',
            rated_issue_count: 3,
            average_rating: 4.7,
            lowest_rating: 4,
            highest_rating: 5,
            roles: ['writer'],
            metadata_complete: true,
            sort_key: 'thread:1',
          },
          weakest_series: null,
          most_rated_series: null,
          highest_rated_issues: [],
          lowest_rated_issues: [],
        },
      }),
    )
    const wrapper = createWrapper()
    const { result } = renderHook(() => useCreatorDetail('creator:7', 50, detailApi), { wrapper })

    await waitFor(() => expect(result.current.isPending).toBe(false))
    expect(result.current.insights?.strongest_series?.thread_title).toBe('Series A')

    getDetail.mockResolvedValue(makePage())
    const empty = renderHook(() => useCreatorDetail('creator:8', 50, detailApi), { wrapper })
    await waitFor(() => expect(empty.result.current.isPending).toBe(false))
    expect(empty.result.current.insights).toBeNull()
  })
})

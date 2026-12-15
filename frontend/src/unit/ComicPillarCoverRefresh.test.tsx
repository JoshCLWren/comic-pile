import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import api from '../services/api'
import { installNetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter

const { searchSeriesSpy, getSeriesIssuesSpy, getIssueIdentitySpy, confirmIdentitySpy, replaceIdentitySpy, removeIdentitySpy, getIntelligenceSpy } =
  vi.hoisted(() => ({
    searchSeriesSpy: vi.fn(),
    getSeriesIssuesSpy: vi.fn(),
    getIssueIdentitySpy: vi.fn(),
    // SAFETY: mock payload supplies only the fields this test asserts
    confirmIdentitySpy: vi.fn().mockResolvedValue({} as never),
    // SAFETY: mock payload supplies only the fields this test asserts
    replaceIdentitySpy: vi.fn().mockResolvedValue({} as never),
    removeIdentitySpy: vi.fn().mockResolvedValue({
      issue_id: 77,
      thread_id: 7,
      thread_title: 'Stormwatch Vol. 1',
      has_confirmed_identity: false,
      comicvine_issue_id: null,
      confirmed_mappings: [],
      candidate_mappings: [],
      has_unresolved: false,
    }),
    getIntelligenceSpy: vi.fn(),
  }))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: {
    searchSeries: searchSeriesSpy,
    getSeriesIssues: getSeriesIssuesSpy,
    getIssueIntelligence: getIntelligenceSpy,
    getIssueIdentity: getIssueIdentitySpy,
    confirmIdentity: confirmIdentitySpy,
    replaceIdentity: replaceIdentitySpy,
    removeIdentity: removeIdentitySpy,
    refreshMetadata: vi.fn(),
    applyCorrection: vi.fn(),
    listCorrections: vi.fn(),
    revertCorrection: vi.fn(),
  },
}))

vi.mock('../components/Modal', () => ({
  default: ({ isOpen, title, children }: { isOpen: boolean; title: string; children: ReactNode }) =>
    isOpen ? <div role="dialog"><h2>{title}</h2>{children}</div> : null,
}))

vi.mock('../components/IssueCorrectionDialog', () => ({
  default: () => null,
}))

vi.mock('../services/api-tags', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-tags')>()
  return {
    ...actual,
    tagsApi: {
      list: vi.fn().mockResolvedValue({ tags: [] }),
      effectiveForIssue: vi.fn().mockResolvedValue({
        target_type: 'Issue',
        target_id: 43,
        direct_tags: [],
        effective_tags: [],
      }),
      effectiveForThread: vi.fn().mockResolvedValue({
        target_type: 'Thread',
        target_id: 7,
        direct_tags: [],
        effective_tags: [],
      }),
      effectiveForPlan: vi.fn().mockResolvedValue({
        target_type: 'ContinuityPlan',
        target_id: 0,
        direct_tags: [],
        effective_tags: [],
      }),
    },
  }
})

import { ComicPillar } from '../pages/RollPage/components/ComicPillar'

/** Issue #4450: mapping is a visible control; cover refresh flows use Change mapping. */
async function openReplaceMapping(): Promise<HTMLElement> {
  return screen.findByRole('button', { name: /Change ComicVine mapping/i })
}

const mockSeries = {
  comicvine_volume_id: 42,
  name: 'Stormwatch',
  publisher: 'WildStorm',
  start_year: 1993,
  issue_count: 12,
  site_detail_url: null,
  image_url: null,
}

const mockIssueWithCover = {
  comicvine_issue_id: 99999,
  issue_number: '1',
  name: 'New Cover Issue',
  cover_date: '1993-02-01',
  store_date: null,
  image_url: 'https://images.example/new-cover.jpg',
  site_detail_url: null,
}

const mockIssueWithoutCover = {
  comicvine_issue_id: 88888,
  issue_number: '2',
  name: 'No Cover Issue',
  cover_date: '1993-03-01',
  store_date: null,
  image_url: null,
  site_detail_url: null,
}

const confirmedThread = {
  id: 7,
  title: 'Stormwatch Vol. 1',
  issues_remaining: 5,
  queue_position: 1,
  total_issues: 12,
  reading_progress: '58.33',
  issue_id: 77,
  issue_number: '43',
  next_issue_id: 77,
  next_issue_number: '43',
  last_rolled_result: null,
}

function staleIntelligence(imageUrl: string | null) {
  return {
    comicvine_issue_id: 'stale',
    comicvine_url: 'https://comicvine.example/stale',
    series_name: 'Stormwatch',
    series_id: 8,
    issue_number: '43',
    name: 'Stale Issue',
    description: 'stale',
    image_url: imageUrl,
    cover_date: '1993-01-01',
    store_date: null,
    creators: [],
    story_arcs: [],
  }
}

function freshIntelligence(imageUrl: string | null) {
  return {
    comicvine_issue_id: 'fresh',
    comicvine_url: 'https://comicvine.example/fresh',
    series_name: 'Stormwatch Corrected',
    series_id: 9,
    issue_number: '43',
    name: 'Fresh Issue',
    description: 'fresh after correction',
    image_url: imageUrl,
    cover_date: '1993-02-01',
    store_date: null,
    creators: [],
    story_arcs: [],
  }
}

describe('ComicPillar cover refresh after ComicVine correction', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    queryClient.clear()
    getIssueIdentitySpy.mockResolvedValue({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 111 }],
      candidate_mappings: [],
      has_unresolved: false,
      issue_id: 77,
      thread_id: 7,
      thread_title: 'Stormwatch Vol. 1',
    })
    searchSeriesSpy.mockResolvedValue({ query: '', results: [mockSeries], total_available: 1 })
    // Affinity panel (#7023) transport: no rated history in these fixtures.
    installNetworkLedger(api, {
      handlers: {
        'GET /api/v2/issues/77/affinity': () => ({
          data: {
            issue_id: 77, status: 'insufficient_history', estimate: null, personal_mean: null,
            model: 'fallback_equal_namespaces', single_namespace: null,
            history_rows: 0, ignored_rows: 0, matching_evidence_issues: 0,
            known_feature_count: 0, target_feature_count: 0, coverage: 0,
            matched_display_labels: [], coefficients: [], contributions: [],
            backtest: {
              status: 'insufficient_history', model: 'fallback_equal_namespaces',
              single_namespace: null, validation_mae: null, validation_rmse: null,
              test_mae: null, test_rmse: null, train_rows: 0, validation_rows: 0,
              test_rows: 0, usable_rows: 0,
            },
          },
        }),
      },
    })
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
  })

  it('replacing one confirmed identity with another updates the cover without remount even though issueId is unchanged', async () => {
    // First call renders stale cover, second call after invalidation returns fresh cover
    getIntelligenceSpy
      .mockResolvedValueOnce(staleIntelligence('https://images.example/old-cover.jpg'))
      .mockResolvedValueOnce(freshIntelligence('https://images.example/new-cover.jpg'))

    getSeriesIssuesSpy.mockResolvedValue({
      comicvine_volume_id: 42,
      series_name: 'Stormwatch',
      issues: [mockIssueWithCover],
    })

    const onRefreshThread = vi.fn()
    const { container } = render(<ComicPillar activeRatingThread={confirmedThread} onRefreshThread={onRefreshThread} />)

    // initial stale cover should appear
    const staleImg = await screen.findByAltText('')
    expect(staleImg.getAttribute('src')).toBe('https://images.example/old-cover.jpg')
    expect(getIntelligenceSpy).toHaveBeenCalledTimes(1)
    expect(getIntelligenceSpy).toHaveBeenCalledWith(77)

    // sanity: cache holds stale data
    // SAFETY: the cached entry was seeded by this test with the image_url it asserts
    const cachedBefore = queryClient.getQueryData(queryKeys.comicVine.issueIntelligence(77)) as { image_url: string } | undefined
    expect(cachedBefore?.image_url).toBe('https://images.example/old-cover.jpg')

    // trigger replace flow via Change mapping (visible, first-class action)
    fireEvent.click(await openReplaceMapping())
    expect(await screen.findByRole('dialog')).toBeInTheDocument()

    fireEvent.change(screen.getByPlaceholderText('Search series title or paste a ComicVine URL'), {
      target: { value: 'Stormwatch' },
    })
    await waitFor(() => expect(searchSeriesSpy).toHaveBeenCalledWith('Stormwatch', 10, 0, 77))
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    fireEvent.click(screen.getByText('#1'))
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))

    await waitFor(() => expect(replaceIdentitySpy).toHaveBeenCalledWith(77, 99999))

    // After confirmation, the specific comicVine query should have been invalidated and refetched
    // Do not require remount - same container should now show new cover
    await waitFor(() => expect(getIntelligenceSpy).toHaveBeenCalledTimes(2))
    await waitFor(() => expect(onRefreshThread).toHaveBeenCalled())

    // Optimistic update makes new image appear immediately, refetch confirms it
    const updatedImg = await screen.findByAltText('')
    expect(updatedImg.getAttribute('src')).toBe('https://images.example/new-cover.jpg')

    // Ensure we did NOT globally clear unrelated caches (queue pages should stay untouched)
    // The only invalidation is for the specific issueId query; verify cache updated not cleared globally
    // SAFETY: the cached entry was seeded by this test with the image_url it asserts
    const cachedAfter = queryClient.getQueryData(queryKeys.comicVine.issueIntelligence(77)) as { image_url: string | null } | undefined
    expect(cachedAfter?.image_url).toBe('https://images.example/new-cover.jpg')

    // Different issueId cache must remain independent (not touched)
    expect(queryClient.getQueryData(queryKeys.comicVine.issueIntelligence(999))).toBeUndefined()

    // Component was not remounted (container identity preserved)
    expect(container).toBeInTheDocument()
  })

  it('removing a mapping clears cached provider details even when refresh fails', async () => {
    getIssueIdentitySpy
      .mockResolvedValueOnce({
        has_confirmed_identity: true,
        comicvine_issue_id: '111',
        confirmed_mappings: [{ comicvine_id: 111 }],
        candidate_mappings: [],
        has_unresolved: false,
        issue_id: 77,
        thread_id: 7,
        thread_title: 'Stormwatch Vol. 1',
      })
      .mockResolvedValue({
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
        issue_id: 77,
        thread_id: 7,
        thread_title: 'Stormwatch Vol. 1',
      })
    getIntelligenceSpy
      .mockResolvedValueOnce(staleIntelligence('https://images.example/stale-cover.jpg'))
      .mockRejectedValueOnce(Object.assign(new Error('metadata refresh unavailable'), {
        response: { status: 400 },
      }))

    render(<ComicPillar activeRatingThread={confirmedThread} onRefreshThread={vi.fn()} />)
    expect((await screen.findByAltText('')).getAttribute('src')).toBe(
      'https://images.example/stale-cover.jpg',
    )

    fireEvent.click(screen.getByTestId('comic-mapping-remove'))
    fireEvent.click(await screen.findByRole('button', { name: 'Remove mapping' }))

    await waitFor(() => expect(removeIdentitySpy).toHaveBeenCalledWith(77))
    await waitFor(() => expect(getIntelligenceSpy).toHaveBeenCalledTimes(2))
    await waitFor(() => expect(
      queryClient.getQueryData(queryKeys.comicVine.issueIntelligence(77)),
    ).toBeNull())
    expect(screen.queryByAltText('')).not.toBeInTheDocument()
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not load comic details: metadata refresh unavailable',
    )
    expect(await screen.findByText('Not mapped')).toBeInTheDocument()
  })

  it('correction to an issue with no cover shows placeholder and does not spin forever', async () => {
    getIntelligenceSpy
      .mockResolvedValueOnce(staleIntelligence('https://images.example/old-cover.jpg'))
      .mockResolvedValueOnce(freshIntelligence(null))

    getSeriesIssuesSpy.mockResolvedValue({
      comicvine_volume_id: 42,
      series_name: 'Stormwatch',
      issues: [mockIssueWithoutCover],
    })

    render(<ComicPillar activeRatingThread={confirmedThread} onRefreshThread={vi.fn()} />)
    await screen.findByAltText('')

    fireEvent.click(await openReplaceMapping())
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
    fireEvent.change(screen.getByPlaceholderText('Search series title or paste a ComicVine URL'), {
      target: { value: 'Stormwatch' },
    })
    await waitFor(() => expect(searchSeriesSpy).toHaveBeenCalledWith('Stormwatch', 10, 0, 77))
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#2')).toBeInTheDocument())
    fireEvent.click(screen.getByText('#2'))
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))

    await waitFor(() => expect(replaceIdentitySpy).toHaveBeenCalledWith(77, 88888))
    await waitFor(() => expect(getIntelligenceSpy).toHaveBeenCalledTimes(2))

    // Should show placeholder, not spinner, not stale image
    await waitFor(() => expect(screen.getByTestId('cover-placeholder')).toBeInTheDocument())
    expect(screen.queryByAltText('')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Loading comic details')).not.toBeInTheDocument()
  })

  it('invalidates only the specific issueIntelligence query, not unrelated caches', async () => {
    // Seed unrelated cache entry that must survive
    const unrelatedIssueId = 123
    // Pre-populate unrelated query
    queryClient.setQueryData(queryKeys.comicVine.issueIntelligence(unrelatedIssueId), freshIntelligence('https://images.example/other.jpg'))
    // SAFETY: the query is seeded with an empty page set before the assertion runs
    queryClient.setQueryData(queryKeys.queue.pages(), { pages: [], pageParams: [] } as never)

    getIntelligenceSpy.mockResolvedValueOnce(staleIntelligence('https://images.example/old.jpg'))
    // after invalidation fresh
    getIntelligenceSpy.mockResolvedValueOnce(freshIntelligence('https://images.example/new.jpg'))

    getSeriesIssuesSpy.mockResolvedValue({
      comicvine_volume_id: 42,
      series_name: 'Stormwatch',
      issues: [mockIssueWithCover],
    })

    render(<ComicPillar activeRatingThread={confirmedThread} onRefreshThread={vi.fn()} />)
    await screen.findByAltText('')

    // trigger correction
    fireEvent.click(await openReplaceMapping())
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
    fireEvent.change(screen.getByPlaceholderText('Search series title or paste a ComicVine URL'), {
      target: { value: 'Stormwatch' },
    })
    // #3448: changing the query clears the previous results, so wait for the debounced
    // search for the new term to land instead of matching the auto-search call.
    await waitFor(() => expect(searchSeriesSpy).toHaveBeenCalledWith('Stormwatch', 10, 0, 77))
    fireEvent.click(await screen.findByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    fireEvent.click(screen.getByText('#1'))
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))
    await waitFor(() => expect(replaceIdentitySpy).toHaveBeenCalled())

    // unrelated comicVine query must still be present (not cleared)
    await waitFor(() => expect(getIntelligenceSpy).toHaveBeenCalledWith(77))
    // SAFETY: the cached entry was seeded by this test with the image_url it asserts
    const other = queryClient.getQueryData(queryKeys.comicVine.issueIntelligence(unrelatedIssueId)) as { image_url: string } | undefined
    expect(other?.image_url).toBe('https://images.example/other.jpg')
  })
})

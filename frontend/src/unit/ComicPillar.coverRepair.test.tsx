/**
 * Roll/Candidates exact-cover repair entry point (#6203).
 *
 * A confirmed ComicVine issue whose cover is absent must offer the standalone
 * exact-ID refresh. Opening it must never enter the mapping dialog, start a
 * series/sibling preview, or trigger read/rating/queue/die changes.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { issueCardsApi } from '../services/issueCardsApi'
import { queueApi } from '../services/api-queue'
import { rollApi } from '../services/api-roll'
import type { RatingThread } from '../pages/RollPage/types'

const {
  getIssueIntelligenceSpy,
  getIssueIdentitySpy,
  searchSeriesSpy,
  refreshMetadataSpy,
} = vi.hoisted(() => ({
  getIssueIntelligenceSpy: vi.fn(),
  getIssueIdentitySpy: vi.fn(),
  searchSeriesSpy: vi.fn(),
  refreshMetadataSpy: vi.fn(),
}))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: {
    searchSeries: searchSeriesSpy,
    getSeriesIssues: vi.fn().mockResolvedValue({ comicvine_volume_id: 42, series_name: '', issues: [] }),
    getIssueIntelligence: getIssueIntelligenceSpy,
    getIssueIdentity: getIssueIdentitySpy,
    confirmIdentity: vi.fn().mockResolvedValue({}),
    replaceIdentity: vi.fn().mockResolvedValue({}),
    removeIdentity: vi.fn().mockResolvedValue({}),
    refreshMetadata: refreshMetadataSpy,
    applyCorrection: vi.fn(),
    listCorrections: vi.fn().mockResolvedValue([]),
    revertCorrection: vi.fn(),
  },
}))

vi.mock('../services/api-tags', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-tags')>()
  return {
    ...actual,
    tagsApi: {
      list: vi.fn().mockResolvedValue({ tags: [] }),
      effectiveForIssue: vi.fn().mockResolvedValue({
        target_type: 'Issue',
        target_id: 77,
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

vi.mock('../pages/RollPage/components/ComicIdentity', () => ({
  ComicIdentity: () => <div data-testid="comic-identity-stub" />,
}))

import { ComicPillar } from '../pages/RollPage/components/ComicPillar'

const confirmedThread: RatingThread = {
  id: 7,
  title: 'X-Men',
  issues_remaining: 5,
  queue_position: 1,
  total_issues: 180,
  reading_progress: '47.00',
  issue_id: 1668,
  issue_number: '96',
  next_issue_id: 1668,
  next_issue_number: '96',
  last_rolled_result: null,
}

describe('ComicPillar exact cover repair (#6203)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    searchSeriesSpy.mockResolvedValue({
      query: '',
      results: [],
      total_available: 0,
      offset: 0,
      limit: 10,
      has_more: false,
      next_offset: null,
    })
    getIssueIdentitySpy.mockResolvedValue({
      issue_id: 1668,
      thread_id: 7,
      thread_title: 'X-Men',
      has_confirmed_identity: true,
      comicvine_issue_id: '36956',
      confirmed_mappings: [],
      candidate_mappings: [],
      has_unresolved: false,
    })
    getIssueIntelligenceSpy.mockResolvedValue(null)
    refreshMetadataSpy.mockResolvedValue({
      issue_id: 1668,
      refreshed: true,
      comicvine_issue_id: '36956',
      outcome: 'complete',
      retry_after_seconds: null,
    })
  })

  it('offers the exact-ID repair for a confirmed missing cover without mapping or reading', async () => {
    const patchIssueSpy = vi.spyOn(issueCardsApi, 'patchIssue')
    const moveQueueSpy = vi.spyOn(queueApi, 'moveToPosition')
    const setDieSpy = vi.spyOn(rollApi, 'setDie')
    const onRefreshThread = vi.fn()

    render(
      <ComicPillar
        activeRatingThread={confirmedThread}
        coverUrl={null}
        onRefreshThread={onRefreshThread}
      />,
    )

    const repair = await screen.findByTestId('comic-mapping-refresh-cover')
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Mapped')
    // The mapping dialog is not opened and no provider search starts.
    expect(
      screen.queryByPlaceholderText('Search series title or paste a ComicVine URL'),
    ).not.toBeInTheDocument()
    expect(searchSeriesSpy).not.toHaveBeenCalled()

    fireEvent.click(repair)

    await waitFor(() => expect(refreshMetadataSpy).toHaveBeenCalledWith(1668))
    expect(
      screen.queryByPlaceholderText('Search series title or paste a ComicVine URL'),
    ).not.toBeInTheDocument()
    expect(screen.queryByTestId('sibling-mapping-offer')).not.toBeInTheDocument()
    // The standalone repair never reads, rates, reorders the queue or changes the die.
    expect(patchIssueSpy).not.toHaveBeenCalled()
    expect(moveQueueSpy).not.toHaveBeenCalled()
    expect(setDieSpy).not.toHaveBeenCalled()
    expect(onRefreshThread).not.toHaveBeenCalled()
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Mapped')

    patchIssueSpy.mockRestore()
    moveQueueSpy.mockRestore()
    setDieSpy.mockRestore()
  })
})

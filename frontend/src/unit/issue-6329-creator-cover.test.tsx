/**
 * Issue #6329: creator summary covers preserve artwork proportions.
 *
 * The reported defect was a grid/flex cross-axis stretch in the creator
 * summary: the text column set the row height, the cover strip inherited it,
 * and each cover filled both frame dimensions. These unit checks pin the two
 * class-level contracts the browser spec (issue-6329-creator-cover-aspect)
 * measures geometrically. They live in their own file because the existing
 * CreatorDetailPage and ComicIssueCard suites are already at their file-size
 * ratchet caps.
 */
import { render, screen, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ComicIssueCover } from '../components/ComicIssueCard'
import CreatorDetailPage from '../pages/CreatorDetailPage'
import { useCreatorDetail } from '../hooks/useCreatorDetail'
import type { CreatorDetailState } from '../hooks/useCreatorDetail'
import { useCreatorSeriesIssues } from '../hooks/useCreatorSeriesIssues'
import type { IssueCard } from '../services/issueCardsApi'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'

vi.mock('../hooks/useCreatorDetail', () => ({
  useCreatorDetail: vi.fn(),
}))

vi.mock('../hooks/useCreatorSeriesIssues', () => ({
  useCreatorSeriesIssues: vi.fn(),
}))

const mockedHook = vi.mocked(useCreatorDetail)
const mockedSeriesIssues = vi.mocked(useCreatorSeriesIssues)

function baseState(): CreatorDetailState {
  return {
    summary: {
      canonical_creator_key: 'creator:7',
      display_name: 'Test Creator',
      normalized_roles: ['writer', 'artist'],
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
    roleStats: [],
    ratingDistribution: null,
    insights: null,
    seriesGroups: [],
    seriesGroupsTotal: 0,
    seriesGroupsComplete: true,
    headlineRoles: ['writer', 'artist'],
    ratedIssues: [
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
    readUnratedIssues: [
      {
        issue_id: 13,
        issue_number: '3',
        thread_id: 2,
        thread_title: 'Series B',
        status: 'read',
        roles: ['artist'],
        effective_rating: null,
        rating_timestamp: null,
        sort_key: '13',
      },
    ],
    upcomingIssues: [
      {
        issue_id: 14,
        issue_number: '4',
        thread_id: 3,
        thread_title: 'Series C',
        status: 'unread',
        roles: ['writer'],
        effective_rating: null,
        rating_timestamp: null,
        sort_key: '0000001:0000004:14',
      },
    ],
    isPending: false,
    isFetchingMore: false,
    isError: false,
    error: null,
    hasMore: false,
    loadMore: vi.fn(),
    refetch: vi.fn(),
  }
}

function renderAt(key: string) {
  return render(
    <MemoryRouter initialEntries={[`/creators/${encodeURIComponent(key)}`]}>
      <Routes>
        <Route path="/creators/:creatorKey" element={<CreatorDetailPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  queryClient.clear()
  mockedHook.mockReturnValue(baseState())
  mockedSeriesIssues.mockReturnValue({
    data: undefined,
    fetchStatus: 'idle',
    issues: [],
    total: 0,
    isPending: false,
    isFetchingMore: false,
    isError: false,
    error: undefined,
    hasMore: false,
    loadMore: async () => undefined,
    refetch: () => undefined,
  })
})

describe('CreatorDetailPage summary cover strip (#6329)', () => {
  const cards: IssueCard[] = [
    {
      issue_id: 11, thread_id: 1, thread_title: 'Series A', issue_number: '1',
      status: 'read', rating: 5, mapping_state: 'confirmed', has_confirmed_identity: true,
      cover_image_url: 'https://example.com/portrait.jpg',
    },
    {
      issue_id: 13, thread_id: 2, thread_title: 'Series B', issue_number: '3',
      status: 'read', rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
      cover_image_url: 'https://example.com/tall.jpg',
    },
    {
      issue_id: 14, thread_id: 3, thread_title: 'Series C', issue_number: '4',
      status: 'unread', rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
      cover_image_url: 'https://example.com/wide.jpg',
    },
  ]

  it('keeps compact frames start-aligned and contains mixed-ratio artwork', () => {
    // The page owns one bounded issue-card batch; seed its exact key instead of
    // adding a per-cover request path to this layout test.
    queryClient.setQueryData(queryKeys.issueCards.list([11, 13, 14]), cards)
    renderAt('creator:7')

    const strip = screen.getByTestId('creator-cover-strip')
    // Grid/flex stretch is the reported regression: the strip must not inherit
    // the summary text column's height and stretch its covers with it.
    expect(strip).toHaveClass('items-start')
    expect(strip).toHaveClass('self-start')

    const frames = screen.getAllByTestId('creator-cover-strip-cover')
    expect(frames).toHaveLength(3)
    for (const frame of frames) {
      expect(frame).toHaveStyle({ aspectRatio: '2 / 3' })
      expect(within(frame).getByRole('img')).toHaveClass('object-contain')
    }
  })
})

describe('shared cover artwork fit (#6329)', () => {
  it('contains default artwork by ratio while hosts can still request a crop', () => {
    const image = 'https://comicvine.gamespot.com/a/uploads/scale_small/cover.jpg'
    const { rerender } = render(
      <ComicIssueCover coverImageUrl={image} threadTitle="Hellboy" issueNumber="1" variant="compact" />,
    )
    // The shared default must never stretch artwork: a wide or tall cover is
    // letterboxed inside the 2:3 frame instead of filling both dimensions.
    expect(screen.getByRole('img', { name: 'Cover for Hellboy #1' })).toHaveClass('object-contain')
    expect(screen.getByTestId('comic-issue-cover')).toHaveStyle({ aspectRatio: '2 / 3' })

    rerender(
      <ComicIssueCover
        coverImageUrl={image}
        threadTitle="Hellboy"
        issueNumber="1"
        variant="compact"
        imageClassName="h-full w-full object-cover"
      />,
    )
    const cropped = screen.getByRole('img', { name: 'Cover for Hellboy #1' })
    expect(cropped).toHaveClass('object-cover')
    expect(cropped).not.toHaveClass('object-contain')
  })
})

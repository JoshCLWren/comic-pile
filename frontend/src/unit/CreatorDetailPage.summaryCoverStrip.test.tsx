import { screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useCreatorDetail } from '../hooks/useCreatorDetail'
import { useCreatorSeriesIssues } from '../hooks/useCreatorSeriesIssues'
import type { IssueCard } from '../services/issueCardsApi'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { baseState, renderAt } from './creatorDetailFixtures'

vi.mock('../hooks/useCreatorDetail', () => ({
  useCreatorDetail: vi.fn(),
}))

vi.mock('../hooks/useCreatorSeriesIssues', () => ({
  useCreatorSeriesIssues: vi.fn(),
}))

const mockedHook = vi.mocked(useCreatorDetail)
const mockedSeriesIssues = vi.mocked(useCreatorSeriesIssues)

beforeEach(() => {
  vi.clearAllMocks()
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

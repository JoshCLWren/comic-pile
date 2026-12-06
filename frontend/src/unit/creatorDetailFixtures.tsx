import { render } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { vi } from 'vitest'
import CreatorDetailPage from '../pages/CreatorDetailPage'
import type { CreatorDetailState } from '../hooks/useCreatorDetail'

export function baseState(overrides: Partial<CreatorDetailState> = {}): CreatorDetailState {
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
    roleStats: [
      { role: 'writer', issue_count: 5, rated_issue_count: 3, average_rating: 4.5 },
      { role: 'cover', issue_count: 1, rated_issue_count: 0, average_rating: null },
    ],
    ratingDistribution: null,
    insights: null,
    seriesGroups: [
      {
        series_key: 'thread:1',
        thread_id: 1,
        thread_title: 'Series A',
        rated_issue_count: 2,
        average_rating: 4.5,
        lowest_rating: 4,
        highest_rating: 5,
        roles: ['writer'],
        unread_issue_count: 0,
        read_unrated_issue_count: 0,
        metadata_complete: true,
        sort_key: '0002:Series A:thread:1',
        population_scope: 'all_verified_credits',
      },
    ],
    seriesGroupsTotal: 1,
    seriesGroupsComplete: true,
    headlineRoles: ['artist', 'colorist', 'inker', 'letterer', 'penciler', 'writer'],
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
    ...overrides,
  }
}

export function renderAt(key: string) {
  return render(
    <MemoryRouter initialEntries={[`/creators/${encodeURIComponent(key)}`]}>
      <Routes>
        <Route path="/creators/:creatorKey" element={<CreatorDetailPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

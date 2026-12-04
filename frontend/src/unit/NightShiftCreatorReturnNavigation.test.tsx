/**
 * Issue #6035: detail navigation must return to the directory with the
 * URL-backed comparison selection intact. Keys are re-validated at each hop so
 * a malformed URL cannot be echoed back into navigation.
 */
import { render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CreatorsPage from '../pages/CreatorsPage'
import CreatorDetailPage from '../pages/CreatorDetailPage'
import { useCreatorsList } from '../hooks/useCreatorsList'
import type { CreatorsListState } from '../hooks/useCreatorsList'
import { useCreatorDetail } from '../hooks/useCreatorDetail'
import type { CreatorDetailState } from '../hooks/useCreatorDetail'
import { useCreatorComparison } from '../hooks/useCreatorComparison'
import type { CreatorListItem } from '../services/api-creators'

vi.mock('../hooks/useCreatorsList', () => ({ useCreatorsList: vi.fn() }))
vi.mock('../hooks/useCreatorComparison', () => ({ useCreatorComparison: vi.fn() }))
vi.mock('../hooks/useCreatorDetail', () => ({ useCreatorDetail: vi.fn() }))
vi.mock('../hooks/useDebounce', () => ({ useDebounce: <T,>(value: T) => value }))

const mockedList = vi.mocked(useCreatorsList)
const mockedComparison = vi.mocked(useCreatorComparison)
const mockedDetail = vi.mocked(useCreatorDetail)

const COVERAGE = {
  rated_issues_total: 2,
  rated_issues_with_creator_metadata: 2,
  ratings_complete: true,
  read_unrated_issues_total: 0,
  read_unrated_issues_with_creator_metadata: 0,
  read_unrated_complete: true,
  unread_issues_total: 0,
  unread_issues_with_creator_metadata: 0,
  upcoming_complete: true,
}

function makeItem(overrides: Partial<CreatorListItem> & { canonical_creator_key: string }): CreatorListItem {
  return {
    display_name: 'A Creator',
    normalized_roles: ['writer'],
    average_rating: 4.5,
    ratings_count: 2,
    ...overrides,
  }
}

function listState(items: CreatorListItem[]): CreatorsListState {
  return {
    items,
    total: items.length,
    coverage: COVERAGE,
    isPending: false,
    isFetchingMore: false,
    isError: false,
    error: null,
    hasMore: false,
    loadMore: vi.fn(),
    refetch: vi.fn(),
  }
}

const BRIAN = makeItem({ canonical_creator_key: 'creator:7', display_name: 'Brian K. Vaughan' })
const STEVE = makeItem({ canonical_creator_key: 'creator:12', display_name: 'Steve McNiven' })

function detailState(): CreatorDetailState {
  return {
    summary: {
      canonical_creator_key: 'creator:7',
      display_name: 'Brian K. Vaughan',
      normalized_roles: ['writer'],
      average_rating: 4.5,
      ratings_count: 2,
      read_unrated_count: 0,
      upcoming_count: 0,
    },
    coverage: COVERAGE,
    roleStats: [],
    ratingDistribution: null,
    insights: null,
    seriesGroups: [],
    seriesGroupsTotal: 0,
    seriesGroupsComplete: true,
    ratedIssues: [],
    headlineRoles: ['writer'],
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

function renderDirectory(search = '') {
  return render(
    <MemoryRouter initialEntries={[`/creators${search}`]}>
      <Routes>
        <Route path="/creators" element={<CreatorsPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

function renderDetail(search = '') {
  return render(
    <MemoryRouter initialEntries={[`/creators/creator%3A7${search}`]}>
      <Routes>
        <Route path="/creators/:creatorKey" element={<CreatorDetailPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  mockedList.mockReturnValue(listState([BRIAN, STEVE]))
  mockedComparison.mockReturnValue({
    data: undefined,
    isPending: false,
    isError: false,
    error: null,
  })
  mockedDetail.mockReturnValue(detailState())
})

describe('Night Shift creator detail return navigation (#6035)', () => {
  it('carries the URL-backed selection into each directory detail link', () => {
    renderDirectory('?keys=creator:7,creator:12')

    expect(screen.getByRole('link', { name: /Brian K\. Vaughan/ })).toHaveAttribute(
      'href',
      '/creators/creator%3A7?keys=creator%3A7%2Ccreator%3A12',
    )
    expect(screen.getByRole('link', { name: /Steve McNiven/ })).toHaveAttribute(
      'href',
      '/creators/creator%3A12?keys=creator%3A7%2Ccreator%3A12',
    )
  })

  it('omits return keys from detail links when nothing is selected', () => {
    renderDirectory()

    expect(screen.getByRole('link', { name: /Brian K\. Vaughan/ })).toHaveAttribute(
      'href',
      '/creators/creator%3A7',
    )
  })

  it('canonicalizes malformed and duplicate keys before they reach a detail link', () => {
    renderDirectory('?keys=creator:7,creator:7,bogus,creator:12')

    expect(screen.getByRole('link', { name: /Brian K\. Vaughan/ })).toHaveAttribute(
      'href',
      '/creators/creator%3A7?keys=creator%3A7%2Ccreator%3A12',
    )
  })

  it('returns to the directory with the selection intact', () => {
    renderDetail('?keys=creator:7,creator:12')

    expect(screen.getByRole('link', { name: 'Creators' })).toHaveAttribute(
      'href',
      '/creators?keys=creator%3A7%2Ccreator%3A12',
    )
  })

  it('drops malformed detail return keys instead of trusting the URL', () => {
    renderDetail('?keys=creator:7,bogus,creator:7,creator:12')

    expect(screen.getByRole('link', { name: 'Creators' })).toHaveAttribute(
      'href',
      '/creators?keys=creator%3A7%2Ccreator%3A12',
    )
  })
})

import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'

const { confirmIdentitySpy, searchSeriesSpy, getSeriesIssuesSpy } = vi.hoisted(() => ({
  // SAFETY: mock payload supplies only the fields this test asserts
  confirmIdentitySpy: vi.fn().mockResolvedValue({} as never),
  searchSeriesSpy: vi.fn(),
  getSeriesIssuesSpy: vi.fn(),
}))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: {
    searchSeries: searchSeriesSpy,
    getSeriesIssues: getSeriesIssuesSpy,
    confirmIdentity: confirmIdentitySpy,
  },
}))

vi.mock('../components/Modal', () => ({
  default: ({ isOpen, title, children }: { isOpen: boolean; title: string; children: ReactNode }) =>
    isOpen ? <div role="dialog"><h2>{title}</h2>{children}</div> : null,
}))

vi.mock('../hooks/useSiblingSeriesMapping', () => ({
  useSiblingSeriesMappingPreview: vi.fn(),
  useCommitSeriesMapping: vi.fn(),
}))

import ComicVineSearchDialog from '../components/ComicVineSearchDialog'

const mockSeries = {
  comicvine_volume_id: 42,
  name: 'Stormwatch',
  publisher: 'WildStorm',
  start_year: 1993,
  issue_count: 12,
  site_detail_url: null,
  image_url: null,
}

const mockIssue = {
  comicvine_issue_id: 36956,
  issue_number: '1',
  name: 'The Dark Side',
  cover_date: '1993-01-01',
  store_date: null,
  image_url: null,
  site_detail_url: null,
}

const defaultProps = (overrides = {}) => ({
  isOpen: true,
  issueId: 43,
  threadTitle: 'Stormwatch Vol. 1',
  issueNumber: '1',
  // SAFETY: the literal is one of the dialog modes under test
  mode: 'confirm' as 'confirm' | 'replace',
  onClose: vi.fn(),
  onConfirmed: vi.fn(),
  ...overrides,
})

describe('ComicVineSearchDialog explainable candidate discovery (#6348)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('ranks candidates, shows evidence, and still allows a lower-ranked choice', async () => {
    const top = {
      ...mockSeries,
      comicvine_volume_id: 42,
      name: 'Stormwatch',
      rank: 1,
      match_score: 0.67,
      evidence: [
        'confirmed sibling issue is in this volume',
        'publisher matches: WildStorm',
      ],
    }
    const lower = {
      comicvine_volume_id: 99,
      name: 'Stormwatch: Team Achilles',
      publisher: 'WildStorm',
      start_year: 2002,
      issue_count: 23,
      site_detail_url: null,
      image_url: null,
      rank: 2,
      match_score: 0.31,
      evidence: ['fuzzy title match 55%: Stormwatch: Team Achilles'],
    }
    searchSeriesSpy.mockResolvedValue({
      query: 'Stormwatch Vol. 1',
      results: [top, lower],
      total_available: 2,
      offset: 0,
      limit: 10,
      has_more: false,
      next_offset: null,
      discovery: {
        issue_id: 43,
        series_name: 'Stormwatch Vol. 1',
        ranked: true,
        reason: null,
        next_steps: [],
      },
    })
    getSeriesIssuesSpy.mockResolvedValue({
      comicvine_volume_id: 99,
      series_name: 'Stormwatch: Team Achilles',
      issues: [{ ...mockIssue, comicvine_issue_id: 777, issue_number: '2' }],
    })

    render(<ComicVineSearchDialog {...defaultProps()} />)

    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    expect(screen.getByTestId('comicvine-discovery-ranked')).toHaveTextContent(
      'You can still choose a lower-ranked series deliberately',
    )
    expect(
      screen.getAllByTestId('comicvine-series-rank').map((element) => element.textContent),
    ).toEqual(['#1 match', '#2 match'])
    expect(screen.getAllByTestId('comicvine-series-evidence')[0]).toHaveTextContent(
      'confirmed sibling issue is in this volume',
    )
    // The first page request carried the local issue context so the backend
    // could rank it by confirmed evidence.
    expect(searchSeriesSpy).toHaveBeenCalledWith('Stormwatch Vol. 1', 10, 0, 43)

    fireEvent.click(screen.getByText('Stormwatch: Team Achilles'))

    await waitFor(() =>
      expect(getSeriesIssuesSpy).toHaveBeenCalledWith(99, 'Stormwatch: Team Achilles'),
    )
    expect(screen.getByTestId('comicvine-selected-series-evidence')).toHaveTextContent(
      'fuzzy title match 55%',
    )
  })

  it('explains an ambiguous result with concrete next steps instead of preselecting', async () => {
    searchSeriesSpy.mockResolvedValue({
      query: 'Stormwatch Vol. 1',
      results: [
        {
          ...mockSeries,
          rank: 1,
          match_score: 0.44,
          evidence: ['exact title match: Stormwatch'],
        },
      ],
      total_available: 1,
      offset: 0,
      limit: 10,
      has_more: false,
      next_offset: null,
      discovery: {
        issue_id: 43,
        series_name: 'Stormwatch Vol. 1',
        ranked: true,
        reason:
          'two equally plausible volume candidates for "Stormwatch Vol. 1": Stormwatch (volume 42) and Stormwatch (volume 77); choose one explicitly',
        next_steps: [
          'Select the intended volume deliberately; equally plausible candidates are never confirmed automatically',
          'Search by a different name or paste a ComicVine volume URL to disambiguate',
        ],
      },
    })

    render(<ComicVineSearchDialog {...defaultProps()} />)

    await waitFor(() =>
      expect(screen.getByTestId('comicvine-discovery-explanation')).toHaveTextContent(
        'two equally plausible volume candidates',
      ),
    )
    const explanation = screen.getByTestId('comicvine-discovery-explanation')
    expect(explanation).toHaveTextContent('paste a ComicVine volume URL')
    expect(explanation).toHaveTextContent('never confirmed automatically')
    expect(confirmIdentitySpy).not.toHaveBeenCalled()
  })
})

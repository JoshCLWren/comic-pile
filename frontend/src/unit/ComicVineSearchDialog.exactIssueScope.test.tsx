/**
 * Exact-issue scope for singular Map/Change (#6203).
 *
 * A confirm or replace from the shared dialog must close on the one selected
 * comic and never request a sibling series preview/commit, and it must not
 * touch read, rating, queue or die state. These cases exercise the reported
 * unread non-frontier X-Men #96 and an already-read remap.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { issueCardsApi } from '../services/issueCardsApi'
import { queueApi } from '../services/api-queue'
import { rollApi } from '../services/api-roll'

const { confirmIdentitySpy, replaceIdentitySpy, searchSeriesSpy, getSeriesIssuesSpy } =
  vi.hoisted(() => ({
    // SAFETY: mock payload supplies only the fields this test asserts
    confirmIdentitySpy: vi.fn().mockResolvedValue({} as never),
    // SAFETY: mock payload supplies only the fields this test asserts
    replaceIdentitySpy: vi.fn().mockResolvedValue({} as never),
    searchSeriesSpy: vi.fn(),
    getSeriesIssuesSpy: vi.fn(),
  }))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: {
    searchSeries: searchSeriesSpy,
    getSeriesIssues: getSeriesIssuesSpy,
    resolveIdentity: vi.fn(),
    getIssueIntelligence: vi.fn(),
    getIssueIdentity: vi.fn(),
    confirmIdentity: confirmIdentitySpy,
    replaceIdentity: replaceIdentitySpy,
    refreshMetadata: vi.fn(),
    applyCorrection: vi.fn(),
    listCorrections: vi.fn(),
    revertCorrection: vi.fn(),
  },
}))

vi.mock('../components/Modal', () => ({
  default: ({
    isOpen,
    title,
    children,
  }: {
    isOpen: boolean
    title: string
    children: ReactNode
  }) =>
    isOpen ? (
      <div role="dialog">
        <h2>{title}</h2>
        {children}
      </div>
    ) : null,
}))

const { commitMappingMutateMock, useSiblingSeriesMappingPreviewMock } = vi.hoisted(() => {
  const commitMappingMutateMock = vi.fn()
  return {
    commitMappingMutateMock,
    useSiblingSeriesMappingPreviewMock: vi.fn(() => ({
      data: null,
      isPending: false,
      isError: false,
      refetch: vi.fn(),
      reset: vi.fn(),
    })),
  }
})

vi.mock('../hooks/useSiblingSeriesMapping', () => ({
  useSiblingSeriesMappingPreview: useSiblingSeriesMappingPreviewMock,
  useCommitSeriesMapping: vi.fn(() => ({
    mutate: commitMappingMutateMock,
    isPending: false,
    isError: false,
    isSuccess: false,
    data: null,
    error: null,
    reset: vi.fn(),
  })),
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

describe('ComicVineSearchDialog exact-issue scope (#6203)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    confirmIdentitySpy.mockReset()
    confirmIdentitySpy.mockResolvedValue({})
    replaceIdentitySpy.mockReset()
    replaceIdentitySpy.mockResolvedValue({})
    searchSeriesSpy.mockReset()
    searchSeriesSpy.mockResolvedValue({
      query: '',
      results: [mockSeries],
      total_available: 1,
      offset: 0,
      limit: 10,
      has_more: false,
      next_offset: null,
    })
    getSeriesIssuesSpy.mockReset()
    getSeriesIssuesSpy.mockResolvedValue({
      comicvine_volume_id: 42,
      series_name: 'Stormwatch',
      issues: [mockIssue],
    })
    useSiblingSeriesMappingPreviewMock.mockClear()
    commitMappingMutateMock.mockClear()
  })

  async function confirmStormwatchIssue() {
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    if (!screen.queryByRole('button', { name: 'Confirm Identity' })) {
      // A non-matching authored number (e.g. X-Men #96) lands on the issue picker.
      fireEvent.click(screen.getByText('#1'))
    }
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument(),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))
  }

  it('confirms an unread non-frontier X-Men #96 without sibling or read/rating/queue/die side effects', async () => {
    const patchIssueSpy = vi.spyOn(issueCardsApi, 'patchIssue')
    const moveQueueSpy = vi.spyOn(queueApi, 'moveToPosition')
    const shuffleQueueSpy = vi.spyOn(queueApi, 'shuffle')
    const setDieSpy = vi.spyOn(rollApi, 'setDie')
    const onClose = vi.fn()
    const onConfirmed = vi.fn()
    render(
      <ComicVineSearchDialog
        {...defaultProps({
          issueId: 1668,
          issueNumber: '96',
          threadTitle: 'X-Men',
          onClose,
          onConfirmed,
        })}
      />,
    )
    await confirmStormwatchIssue()
    await waitFor(() => expect(confirmIdentitySpy).toHaveBeenCalledWith(1668, 36956))
    expect(onConfirmed).toHaveBeenCalledTimes(1)
    // The individual mapping is complete and explicit; batch review is opt-in only.
    expect(await screen.findByTestId('comicvine-map-only')).toBeInTheDocument()
    expect(screen.getByTestId('comicvine-review-siblings')).toBeInTheDocument()
    expect(onClose).not.toHaveBeenCalled()
    expect(useSiblingSeriesMappingPreviewMock).not.toHaveBeenCalled()
    expect(commitMappingMutateMock).not.toHaveBeenCalled()
    fireEvent.click(screen.getByTestId('comicvine-map-only'))
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(useSiblingSeriesMappingPreviewMock).not.toHaveBeenCalled()
    expect(commitMappingMutateMock).not.toHaveBeenCalled()
    // Exact cover maintenance never writes read/rating/queue/die state.
    expect(patchIssueSpy).not.toHaveBeenCalled()
    expect(moveQueueSpy).not.toHaveBeenCalled()
    expect(shuffleQueueSpy).not.toHaveBeenCalled()
    expect(setDieSpy).not.toHaveBeenCalled()
    patchIssueSpy.mockRestore()
    moveQueueSpy.mockRestore()
    shuffleQueueSpy.mockRestore()
    setDieSpy.mockRestore()
  })

  it('replaces an already-read issue without sibling or read/rating/queue/die side effects', async () => {
    const patchIssueSpy = vi.spyOn(issueCardsApi, 'patchIssue')
    const moveQueueSpy = vi.spyOn(queueApi, 'moveToFront')
    const setDieSpy = vi.spyOn(rollApi, 'setDie')
    const onClose = vi.fn()
    render(
      <ComicVineSearchDialog
        {...defaultProps({
          issueId: 1668,
          issueNumber: '96',
          threadTitle: 'X-Men',
          mode: 'replace',
          onClose,
        })}
      />,
    )
    await confirmStormwatchIssue()
    await waitFor(() => expect(replaceIdentitySpy).toHaveBeenCalledWith(1668, 36956))
    expect(confirmIdentitySpy).not.toHaveBeenCalled()
    expect(await screen.findByTestId('comicvine-map-only')).toBeInTheDocument()
    expect(onClose).not.toHaveBeenCalled()
    expect(useSiblingSeriesMappingPreviewMock).not.toHaveBeenCalled()
    expect(commitMappingMutateMock).not.toHaveBeenCalled()
    fireEvent.click(screen.getByTestId('comicvine-map-only'))
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(patchIssueSpy).not.toHaveBeenCalled()
    expect(moveQueueSpy).not.toHaveBeenCalled()
    expect(setDieSpy).not.toHaveBeenCalled()
    patchIssueSpy.mockRestore()
    moveQueueSpy.mockRestore()
    setDieSpy.mockRestore()
  })
})

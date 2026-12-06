/**
 * Shared issue mapping control (#4450).
 *
 * Guards the owner-approved contract: every owned issue card exposes a
 * visible Map/Change/Review action, mapping is optional for reading, search
 * runs only on demand, and provider-only entries never hit the owner-scoped
 * mapping mutation.
 */
import { render, screen, waitFor, fireEvent, renderHook, act } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { IssueIdentityResponse, MetadataRefreshResponse } from '../services/api-comicvine'
import { comicVineApi } from '../services/api-comicvine'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { useComicIssueMapping } from '../hooks/useComicIssueMapping'
import { issueCardsApi } from '../services/issueCardsApi'
import { queueApi } from '../services/api-queue'
import { rollApi } from '../services/api-roll'

const {
  searchSeriesSpy,
  getIssueIdentitySpy,
  confirmIdentitySpy,
  replaceIdentitySpy,
  removeIdentitySpy,
  refreshMetadataSpy,
} =
  vi.hoisted(() => ({
    searchSeriesSpy: vi.fn(),
    getIssueIdentitySpy: vi.fn(),
    confirmIdentitySpy: vi.fn(),
    replaceIdentitySpy: vi.fn(),
    removeIdentitySpy: vi.fn(),
    refreshMetadataSpy: vi.fn(),
  }))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: {
    searchSeries: searchSeriesSpy,
    getSeriesIssues: vi.fn().mockResolvedValue({ comicvine_volume_id: 42, series_name: '', issues: [] }),
    getIssueIntelligence: vi.fn().mockResolvedValue(null),
    getIssueIdentity: getIssueIdentitySpy,
    confirmIdentity: confirmIdentitySpy,
    replaceIdentity: replaceIdentitySpy,
    removeIdentity: removeIdentitySpy,
    refreshMetadata: refreshMetadataSpy,
    applyCorrection: vi.fn(),
    listCorrections: vi.fn().mockResolvedValue([]),
    revertCorrection: vi.fn(),
  },
}))

vi.mock('../query/queryClient', () => ({
  queryClient: {
    cancelQueries: vi.fn().mockResolvedValue(undefined),
    invalidateQueries: vi.fn().mockResolvedValue(undefined),
    setQueryData: vi.fn(),
    getQueriesData: vi.fn(() => []),
  },
}))

import ComicIssueMappingAction from '../components/ComicIssueMappingAction'

const UNMAPPED: IssueIdentityResponse = {
  issue_id: 77,
  thread_id: 7,
  thread_title: 'Hellboy in Hell',
  has_confirmed_identity: false,
  comicvine_issue_id: null,
  confirmed_mappings: [],
  candidate_mappings: [],
  has_unresolved: false,
}

const MAPPED: IssueIdentityResponse = {
  ...UNMAPPED,
  has_confirmed_identity: true,
  comicvine_issue_id: '36956',
  confirmed_mappings: [],
}

const AMBIGUOUS: IssueIdentityResponse = {
  ...UNMAPPED,
  has_unresolved: true,
  candidate_mappings: [
    {
      external_identity_id: 1,
      provider: 'comicvine',
      comicvine_id: '36956',
      status: 'candidate',
      confidence: null,
      evidence_source: null,
      created_at: null,
    },
  ],
}

beforeEach(() => {
  vi.clearAllMocks()
  getIssueIdentitySpy.mockResolvedValue(UNMAPPED)
  confirmIdentitySpy.mockResolvedValue(MAPPED)
  removeIdentitySpy.mockResolvedValue(UNMAPPED)
  const mockedRefresh = vi.mocked(comicVineApi.refreshMetadata)
  mockedRefresh.mockReset()
  mockedRefresh.mockResolvedValue({
    issue_id: 77,
    refreshed: true,
    comicvine_issue_id: '36956',
    outcome: 'complete',
    retry_after_seconds: null,
  })
})

describe('ComicIssueMappingAction', () => {
  it('shows a visible Map comic action for an unmapped owned issue without opening a search', async () => {
    render(
      <ComicIssueMappingAction issueId={77} threadTitle="Hellboy in Hell" issueNumber="1" />,
    )
    expect(await screen.findByTestId('comic-mapping-map')).toHaveTextContent('Map comic')
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not mapped')
    expect(searchSeriesSpy).not.toHaveBeenCalled()
  })

  it('shows a loading mapping state on mount instead of a transient unmapped state (#5264)', async () => {
    let resolveIdentity: (value: IssueIdentityResponse) => void = () => {}
    getIssueIdentitySpy.mockReturnValueOnce(
      new Promise<IssueIdentityResponse>((resolve) => {
        resolveIdentity = resolve
      }),
    )

    render(
      <ComicIssueMappingAction issueId={77} threadTitle="Hellboy in Hell" issueNumber="1" />,
    )

    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Checking mapping…')
    expect(screen.queryByText('Not mapped')).toBeNull()

    resolveIdentity(UNMAPPED)
    expect(await screen.findByTestId('comic-mapping-map')).toHaveTextContent('Map comic')
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not mapped')
  })

  it('shows Mapped plus Change mapping for a mapped issue', () => {
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
      />,
    )
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Mapped')
    expect(screen.getByTestId('comic-mapping-change')).toHaveTextContent('Change mapping')
    expect(screen.getByTestId('comic-mapping-remove')).toBeTruthy()
    expect(getIssueIdentitySpy).not.toHaveBeenCalled()
  })

  it('repairs a mapped issue with a missing cover through its exact confirmed ID', async () => {
    const onMapped = vi.fn().mockResolvedValue(undefined)
    const patchIssueSpy = vi.spyOn(issueCardsApi, 'patchIssue')
    const moveQueueSpy = vi.spyOn(queueApi, 'moveToPosition')
    const setDieSpy = vi.spyOn(rollApi, 'setDie')
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
        coverMissing
        onMapped={onMapped}
      />,
    )

    fireEvent.click(screen.getByTestId('comic-mapping-refresh-cover'))

    await waitFor(() => expect(refreshMetadataSpy).toHaveBeenCalledWith(77))
    expect(await screen.findByText('ComicVine details refreshed.')).toBeInTheDocument()
    // The repair is standalone: it never removes, remaps, or opens the dialog.
    expect(confirmIdentitySpy).not.toHaveBeenCalled()
    expect(replaceIdentitySpy).not.toHaveBeenCalled()
    expect(removeIdentitySpy).not.toHaveBeenCalled()
    // Nor does it write read/rating, reorder the queue, or change the die.
    expect(patchIssueSpy).not.toHaveBeenCalled()
    expect(moveQueueSpy).not.toHaveBeenCalled()
    expect(setDieSpy).not.toHaveBeenCalled()
    expect(screen.queryByText('Find ComicVine Match')).not.toBeInTheDocument()
    expect(screen.queryByText('Confirm Identity')).not.toBeInTheDocument()
    // Re-reading the shared card projection is what makes the persisted cover
    // appear on every surface and after reload.
    await waitFor(() =>
      expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
        queryKey: queryKeys.issueCards.all,
      }),
    )
    // The confirmed mapping state is untouched.
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Mapped')
    expect(screen.getByTestId('comic-mapping-change')).toBeInTheDocument()
    patchIssueSpy.mockRestore()
    moveQueueSpy.mockRestore()
    setDieSpy.mockRestore()
  })

  it('keeps the confirmed identity and offers a truthful Retry when cover refresh fails', async () => {
    vi.mocked(comicVineApi.refreshMetadata).mockRejectedValue(new Error('provider down'))
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
        coverMissing
      />,
    )

    fireEvent.click(screen.getByTestId('comic-mapping-refresh-cover'))

    expect(await screen.findByTestId('creator-status-failed')).toHaveTextContent(
      'Could not refresh this comic. Your mapping is safe — try again.',
    )
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Mapped')
    expect(removeIdentitySpy).not.toHaveBeenCalled()
    expect(confirmIdentitySpy).not.toHaveBeenCalled()
    expect(replaceIdentitySpy).not.toHaveBeenCalled()

    vi.mocked(comicVineApi.refreshMetadata).mockResolvedValue(
      // SAFETY: this response is the generated MetadataRefreshResponse contract
      {
        issue_id: 77,
        refreshed: true,
        comicvine_issue_id: '36956',
        outcome: 'complete',
        retry_after_seconds: null,
      } as MetadataRefreshResponse,
    )
    fireEvent.click(screen.getByTestId('creator-metadata-retry'))
    await waitFor(() => expect(refreshMetadataSpy).toHaveBeenCalledTimes(2))
    expect(await screen.findByText('ComicVine details refreshed.')).toBeInTheDocument()
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Mapped')
  })

  it('does not offer cover repair when the cover is present or its state is unknown', () => {
    const { rerender } = render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
      />,
    )
    expect(screen.queryByTestId('comic-mapping-refresh-cover')).not.toBeInTheDocument()

    rerender(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
        coverMissing={false}
      />,
    )
    expect(screen.queryByTestId('comic-mapping-refresh-cover')).not.toBeInTheDocument()
  })

  it('shows Review mapping for ambiguous candidates without auto-confirming', () => {
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={AMBIGUOUS}
      />,
    )
    expect(screen.getByTestId('comic-mapping-map')).toHaveTextContent('Review mapping')
    expect(confirmIdentitySpy).not.toHaveBeenCalled()
  })

  it('renders a non-blocking error status with Retry when the identity lookup fails', async () => {
    getIssueIdentitySpy.mockRejectedValueOnce(new Error('offline'))
    render(
      <ComicIssueMappingAction issueId={77} threadTitle="Hellboy in Hell" issueNumber="1" />,
    )
    expect(await screen.findByTestId('comic-mapping-retry')).toBeTruthy()
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Mapping status unavailable')
    // Reading actions are owned by the parent card and stay enabled.
    expect(screen.getByTestId('comic-mapping-map')).toBeTruthy()
  })

  it('offers Add to ComicPile instead of mapping for provider-only entries', () => {
    const onAdd = vi.fn()
    render(
      <ComicIssueMappingAction
        issueId={null}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        isOwned={false}
        onAddToLibrary={onAdd}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'Add to ComicPile' }))
    expect(onAdd).toHaveBeenCalledTimes(1)
    expect(getIssueIdentitySpy).not.toHaveBeenCalled()
    expect(screen.queryByTestId('comic-mapping-map')).toBeNull()
  })

  it('opens the shared search dialog only after the reader asks for it', async () => {
    searchSeriesSpy.mockResolvedValue({
      query: 'Hellboy in Hell',
      results: [],
      total_available: 0,
      offset: 0,
      limit: 10,
      has_more: false,
      next_offset: null,
    })
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={UNMAPPED}
      />,
    )
    fireEvent.click(screen.getByTestId('comic-mapping-map'))
    await waitFor(() => expect(searchSeriesSpy).toHaveBeenCalled())
  })

  it('removes the mapping through the accessible confirm dialog and refetches', async () => {
    const onMapped = vi.fn().mockResolvedValue(undefined)
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
        onMapped={onMapped}
      />,
    )
    fireEvent.click(screen.getByTestId('comic-mapping-remove'))
    fireEvent.click(await screen.findByText('Remove mapping'))
    await waitFor(() => expect(removeIdentitySpy).toHaveBeenCalledWith(77))
    await waitFor(() => expect(queryClient.setQueryData).toHaveBeenCalledWith(
      queryKeys.comicVine.issueIntelligence(77),
      null,
    ))
    await waitFor(() => expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.comicVine.issueIntelligence(77),
      exact: true,
    }))
    // A committed removal reconciles every reader surface, not only the
    // provider identity buckets cleared above.
    for (const key of [
      queryKeys.roll.bootstrap(),
      queryKeys.queue.all,
      queryKeys.customCBLs.all,
      queryKeys.readingPlans.all,
      queryKeys.activity.all,
      queryKeys.issueCards.all,
    ]) {
      expect(queryClient.invalidateQueries).toHaveBeenCalledWith(
        expect.objectContaining({ queryKey: key }),
      )
    }
    await waitFor(() => expect(onMapped).toHaveBeenCalled())
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not mapped')
    expect(screen.getByTestId('comic-mapping-map')).toHaveTextContent('Map comic')
    expect(screen.queryByTestId('comic-mapping-change')).not.toBeInTheDocument()
    expect(screen.queryByTestId('comic-mapping-remove')).not.toBeInTheDocument()
  })

  it('keeps a successful removal visible when identity reconciliation fails', async () => {
    const onMapped = vi.fn().mockResolvedValue(undefined)
    getIssueIdentitySpy.mockRejectedValue(new Error('identity refresh offline'))
    const { rerender } = render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
        onMapped={onMapped}
      />,
    )

    fireEvent.click(screen.getByTestId('comic-mapping-remove'))
    fireEvent.click(await screen.findByText('Remove mapping'))

    await waitFor(() => expect(removeIdentitySpy).toHaveBeenCalledWith(77))
    await waitFor(() =>
      expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not mapped'),
    )
    rerender(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={{ ...MAPPED }}
        onMapped={onMapped}
      />,
    )
    await waitFor(() =>
      expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not mapped'),
    )
    expect(screen.getByTestId('comic-mapping-map')).toHaveTextContent('Map comic')
    expect(screen.queryByTestId('comic-mapping-retry')).not.toBeInTheDocument()
    expect(screen.queryByTestId('comic-mapping-change')).not.toBeInTheDocument()
    expect(screen.queryByTestId('comic-mapping-remove')).not.toBeInTheDocument()
    await waitFor(() => expect(onMapped).toHaveBeenCalled())
  })

  it('ignores close while a mapping removal is in flight', async () => {
    let resolveRemoval!: (value: IssueIdentityResponse) => void
    removeIdentitySpy.mockImplementation(
      () => new Promise<IssueIdentityResponse>((resolve) => { resolveRemoval = resolve }),
    )
    const { result } = renderHook(() =>
      useComicIssueMapping({
        issueId: 77,
        threadTitle: 'Hellboy in Hell',
        issueNumber: '1',
        initialIdentity: MAPPED,
      }),
    )

    act(() => { result.current.openRemoveDialog() })
    expect(result.current.isRemoveDialogOpen).toBe(true)

    let removePromise!: Promise<void>
    act(() => { removePromise = result.current.handleRemoveMapping() })
    await waitFor(() => expect(result.current.isRemovingMapping).toBe(true))

    act(() => { result.current.closeRemoveDialog() })
    expect(result.current.isRemoveDialogOpen).toBe(true)

    await act(async () => {
      resolveRemoval(UNMAPPED)
      await removePromise
    })
    expect(result.current.isRemoveDialogOpen).toBe(false)
  })

  it('shows a fallback message when mapping removal throws a non-Error value', async () => {
    removeIdentitySpy.mockRejectedValue('boom')

    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
      />,
    )

    fireEvent.click(screen.getByTestId('comic-mapping-remove'))
    fireEvent.click(await screen.findByText('Remove mapping'))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not remove the ComicVine mapping.',
    )
    // A failed removal never committed, so no mapping surface is invalidated.
    expect(queryClient.invalidateQueries).not.toHaveBeenCalled()
  })

  it('does not invalidate mapping caches when the mapping dialog is cancelled', async () => {
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
      />,
    )

    fireEvent.click(screen.getByTestId('comic-mapping-change'))
    fireEvent.click(await screen.findByLabelText('Close modal'))

    expect(confirmIdentitySpy).not.toHaveBeenCalled()
    expect(replaceIdentitySpy).not.toHaveBeenCalled()
    expect(queryClient.invalidateQueries).not.toHaveBeenCalled()
  })

  it('invalidates once when a failed removal is retried', async () => {
    removeIdentitySpy.mockRejectedValueOnce(new Error('offline'))
    const { result } = renderHook(() =>
      useComicIssueMapping({
        issueId: 77,
        threadTitle: 'Hellboy in Hell',
        issueNumber: '1',
        initialIdentity: MAPPED,
      }),
    )

    await act(async () => { await result.current.handleRemoveMapping() })
    expect(queryClient.invalidateQueries).not.toHaveBeenCalled()

    await act(async () => { await result.current.handleRemoveMapping() })
    expect(queryClient.invalidateQueries).toHaveBeenCalledWith(
      expect.objectContaining({ queryKey: queryKeys.roll.bootstrap() }),
    )
  })

  it('labels the mapping action with both authored and provider numbers (#4652)', () => {
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Saga"
        issueNumber="3"
        issueNumberAlias="100"
        providerIssueNumber="101"
        initialIdentity={MAPPED}
      />,
    )
    expect(screen.getByTestId('comic-mapping-change')).toHaveAttribute(
      'aria-label',
      'Change ComicVine mapping for issue #3 (100) [CV #101]',
    )
  })
})

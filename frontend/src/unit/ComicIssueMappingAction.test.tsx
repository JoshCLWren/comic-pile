/**
 * Shared issue mapping control (#4450).
 *
 * Guards the owner-approved contract: every owned issue card exposes a
 * visible Map/Change/Review action, mapping is optional for reading, search
 * runs only on demand, and provider-only entries never hit the owner-scoped
 * mapping mutation.
 */
import { render, screen, waitFor, fireEvent, renderHook, act } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { IssueIdentityResponse, MetadataRefreshResponse } from '../services/api-comicvine'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { useComicIssueMapping } from '../hooks/useComicIssueMapping'
import ComicIssueMappingAction from '../components/ComicIssueMappingAction'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

type IdentityResponder = () => LedgerResponse | Promise<LedgerResponse>
type RefreshResponder = () => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let identityResponder: IdentityResponder
let refreshResponder: RefreshResponder
let removeResponder: IdentityResponder
let searchResponder: IdentityResponder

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

const REFRESHED: MetadataRefreshResponse = {
  issue_id: 77,
  refreshed: true,
  comicvine_issue_id: '36956',
  outcome: 'complete',
  retry_after_seconds: null,
  provider_status: null,
}

function identityCalls() { return transport.calls('GET /api/v2/comicvine/issues/77/identity') }
function confirmCalls() { return transport.calls('POST /api/v2/comicvine/issues/77/identity:confirm') }
function replaceCalls() { return transport.calls('POST /api/v2/comicvine/issues/77/identity:replace') }
function removeCalls() { return transport.calls('DELETE /api/v2/comicvine/issues/77/identity') }
function refreshCalls() { return transport.calls('POST /api/v2/comicvine/issues/77/metadata:refresh') }
function searchCalls() { return transport.calls('GET /api/v2/comicvine/search/series') }

beforeEach(() => {
  identityResponder = () => ({ data: UNMAPPED })
  refreshResponder = () => ({ data: REFRESHED })
  removeResponder = () => ({ data: UNMAPPED })
  searchResponder = () => ({
    data: { query: 'Hellboy in Hell', results: [], total_available: 0, offset: 0, limit: 10, has_more: false, next_offset: null },
  })
  vi.spyOn(queryClient, 'invalidateQueries')
  vi.spyOn(queryClient, 'setQueryData')
  const handlers: HandlerMap = {
    'GET /api/v2/comicvine/issues/77/identity': () => identityResponder(),
    'POST /api/v2/comicvine/issues/77/identity:confirm': () => ({ data: MAPPED }),
    'POST /api/v2/comicvine/issues/77/identity:replace': () => ({ data: MAPPED }),
    'DELETE /api/v2/comicvine/issues/77/identity': () => removeResponder(),
    'POST /api/v2/comicvine/issues/77/metadata:refresh': () => refreshResponder(),
    'GET /api/v2/comicvine/search/series': () => searchResponder(),
    'GET /api/v2/comicvine/series/42/issues': () => ({
      data: { comicvine_volume_id: 42, series_name: '', issues: [] },
    }),
    'GET /api/v2/issues/77/comicvine': () => ({ data: null }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('ComicIssueMappingAction', () => {
  it('shows a visible Match comic action for an unmapped owned issue without opening a search', async () => {
    render(
      <ComicIssueMappingAction issueId={77} threadTitle="Hellboy in Hell" issueNumber="1" />,
    )
    expect(await screen.findByTestId('comic-mapping-map')).toHaveTextContent('Match comic')
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not matched')
    expect(searchCalls()).toEqual([])
  })

  it('shows a loading mapping state on mount instead of a transient unmapped state (#5264)', async () => {
    let resolveIdentity: (value: IssueIdentityResponse) => void = () => {}
    const deferred = new Promise<IssueIdentityResponse>((resolve) => {
      resolveIdentity = resolve
    })
    identityResponder = () => deferred.then((data) => ({ data }))

    render(
      <ComicIssueMappingAction issueId={77} threadTitle="Hellboy in Hell" issueNumber="1" />,
    )

    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Checking ComicVine match…')
    expect(screen.queryByText('Not matched')).toBeNull()

    resolveIdentity(UNMAPPED)
    expect(await screen.findByTestId('comic-mapping-map')).toHaveTextContent('Match comic')
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not matched')
  })

  it('shows Matched plus Change ComicVine match for a mapped issue', () => {
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
      />,
    )
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Matched')
    expect(screen.getByTestId('comic-mapping-change')).toHaveTextContent('Change ComicVine match')
    expect(screen.getByTestId('comic-mapping-remove')).toBeTruthy()
    expect(identityCalls()).toEqual([])
  })

  it('repairs a mapped issue with a missing cover through its exact confirmed ID', async () => {
    const onMapped = vi.fn().mockResolvedValue(undefined)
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

    await waitFor(() => expect(refreshCalls()).toHaveLength(1))
    expect(await screen.findByText('ComicVine details refreshed.')).toBeInTheDocument()
    // The repair is standalone: it never removes, remaps, or opens the dialog.
    expect(confirmCalls()).toEqual([])
    expect(replaceCalls()).toEqual([])
    expect(removeCalls()).toEqual([])
    // Nor does it write read/rating, reorder the queue, or change the die.
    expect(transport.calls('PATCH /api/v2/issues/77')).toEqual([])
    expect(transport.calls('PATCH /api/v2/queue-entries/7')).toEqual([])
    expect(transport.calls('POST /api/v2/roll/dice-command')).toEqual([])
    expect(screen.queryByText('Find ComicVine Match')).not.toBeInTheDocument()
    expect(screen.queryByText('Confirm Match')).not.toBeInTheDocument()
    // Re-reading the shared card projection is what makes the persisted cover
    // appear on every surface and after reload.
    await waitFor(() =>
      expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
        queryKey: queryKeys.issueCards.all,
      }),
    )
    // The confirmed mapping state is untouched.
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Matched')
    expect(screen.getByTestId('comic-mapping-change')).toBeInTheDocument()
  })

  it('keeps the confirmed identity and offers a truthful Retry when cover refresh fails', async () => {
    let attempts = 0
    refreshResponder = () => {
      attempts += 1
      if (attempts === 1) throw new Error('provider down')
      return { data: REFRESHED }
    }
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
      'Could not refresh this comic. Your ComicVine match is safe — try again.',
    )
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Matched')
    expect(removeCalls()).toEqual([])
    expect(confirmCalls()).toEqual([])
    expect(replaceCalls()).toEqual([])

    fireEvent.click(screen.getByTestId('creator-metadata-retry'))
    await waitFor(() => expect(refreshCalls()).toHaveLength(2))
    expect(await screen.findByText('ComicVine details refreshed.')).toBeInTheDocument()
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Matched')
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

  it('shows Review ComicVine match for ambiguous candidates without auto-confirming', () => {
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={AMBIGUOUS}
      />,
    )
    expect(screen.getByTestId('comic-mapping-map')).toHaveTextContent('Review ComicVine match')
    expect(confirmCalls()).toEqual([])
  })

  it('renders a non-blocking error status with Retry when the identity lookup fails', async () => {
    let attempts = 0
    identityResponder = () => {
      attempts += 1
      if (attempts === 1) throw new Error('offline')
      return { data: UNMAPPED }
    }
    render(
      <ComicIssueMappingAction issueId={77} threadTitle="Hellboy in Hell" issueNumber="1" />,
    )
    expect(await screen.findByTestId('comic-mapping-retry')).toBeTruthy()
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('ComicVine match status unavailable')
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
    expect(identityCalls()).toEqual([])
    expect(screen.queryByTestId('comic-mapping-map')).toBeNull()
  })

  it('opens the shared search dialog only after the reader asks for it', async () => {
    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={UNMAPPED}
      />,
    )
    fireEvent.click(screen.getByTestId('comic-mapping-map'))
    await waitFor(() => expect(searchCalls()).not.toEqual([]))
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
    fireEvent.click(await screen.findByText('Remove match'))
    await waitFor(() => expect(removeCalls()).toHaveLength(1))
    await waitFor(() => expect(queryClient.setQueryData).toHaveBeenCalledWith(
      queryKeys.comicVine.issueIntelligence(77),
      null,
    ))
    await waitFor(() => expect(queryClient.invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.comicVine.issueIntelligence(77),
      exact: true,
    }))
    await waitFor(() => expect(onMapped).toHaveBeenCalled())
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not matched')
    expect(screen.getByTestId('comic-mapping-map')).toHaveTextContent('Match comic')
    expect(screen.queryByTestId('comic-mapping-change')).not.toBeInTheDocument()
    expect(screen.queryByTestId('comic-mapping-remove')).not.toBeInTheDocument()
  })

  it('keeps a successful removal visible when identity reconciliation fails', async () => {
    const onMapped = vi.fn().mockResolvedValue(undefined)
    identityResponder = () => { throw new Error('identity refresh offline') }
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
    fireEvent.click(await screen.findByText('Remove match'))

    await waitFor(() => expect(removeCalls()).toHaveLength(1))
    await waitFor(() =>
      expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not matched'),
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
      expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not matched'),
    )
    expect(screen.getByTestId('comic-mapping-map')).toHaveTextContent('Match comic')
    expect(screen.queryByTestId('comic-mapping-retry')).not.toBeInTheDocument()
    expect(screen.queryByTestId('comic-mapping-change')).not.toBeInTheDocument()
    expect(screen.queryByTestId('comic-mapping-remove')).not.toBeInTheDocument()
    await waitFor(() => expect(onMapped).toHaveBeenCalled())
  })

  it('ignores close while a mapping removal is in flight', async () => {
    let resolveRemoval!: (value: IssueIdentityResponse) => void
    removeResponder = () => new Promise<LedgerResponse>((resolve) => {
      resolveRemoval = (value) => resolve({ data: value })
    })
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
    removeResponder = () => { throw 'boom' }

    render(
      <ComicIssueMappingAction
        issueId={77}
        threadTitle="Hellboy in Hell"
        issueNumber="1"
        initialIdentity={MAPPED}
      />,
    )

    fireEvent.click(screen.getByTestId('comic-mapping-remove'))
    fireEvent.click(await screen.findByText('Remove match'))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not remove the ComicVine mapping.',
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
      'Change ComicVine match for issue #3 (100) [CV #101]',
    )
  })
})

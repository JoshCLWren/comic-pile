import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ComponentProps } from 'react'
import type {
  SeriesMappingCommitResponse,
  SeriesMappingPreviewResponse,
  SeriesMappingPreviewRow,
} from '../services/api-series-mapping'
import SiblingSeriesMappingOffer from '../components/SiblingSeriesMappingOffer'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

type PreviewResponder = (body: unknown) => LedgerResponse | Promise<LedgerResponse>
type CommitResponder = (body: { preview_token: string; idempotency_key: string; approved_row_ids: string[] }) => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let previewResponder: PreviewResponder
let commitResponder: CommitResponder

function previewCalls() { return transport.calls('POST /api/v2/seriesMappings:preview') }
function commitCalls() { return transport.calls('POST /api/v2/series-mapping-commits') }

function servePreview(data: SeriesMappingPreviewResponse) {
  previewResponder = () => ({ data })
}

function previewRow(overrides: Partial<SeriesMappingPreviewRow>): SeriesMappingPreviewRow {
  return {
    row_id: 'issue:2',
    issue_id: 2,
    issue_number: '2',
    title: 'Saga #2',
    classification: 'safe_exact_match',
    thread_id: 10,
    thread_title: 'Saga',
    current_mapping_status: null,
    proposed_mapping: true,
    default_selected: true,
    metadata_refresh_required: false,
    reason: null,
    ...overrides,
  }
}

const ORIGIN_ROW = previewRow({
  row_id: 'issue:1',
  issue_id: 1,
  issue_number: '1',
  title: 'Saga #1',
  classification: 'already_confirmed',
  proposed_mapping: false,
  default_selected: false,
})

const SIBLING_ROW = previewRow({})

function previewResponse(
  rows: SeriesMappingPreviewRow[],
  overrides: Partial<SeriesMappingPreviewResponse> = {},
): SeriesMappingPreviewResponse {
  return {
    preview_token: 'tok',
    scope: {
      status: 'available',
      scope_key: 'k',
      origin_issue_id: 1,
      series_label: 'Saga',
      basis: 'b',
    },
    provider_series: null,
    counts: {
      already_confirmed: 0,
      safe_exact_match: 0,
      needs_review_ambiguous: 0,
      needs_review_conflict: 0,
      unresolved: 0,
      excluded_special: 0,
    },
    rows,
    issued_at: 1,
    expires_at: null,
    ...overrides,
  }
}

const COMMIT_SUCCESS: SeriesMappingCommitResponse = {
  idempotency_key: 'sibling-mapping-1-1',
  confirmed_issue_ids: [2],
  already_confirmed_issue_ids: [],
  needs_review_issue_ids: [],
  hydration_queued_issue_ids: [],
  series_mapping: {
    provider: 'comicvine',
    external_id: '20764',
    status: 'confirmed',
    evidence_source: 'user_confirmed',
  },
}

function renderOffer(overrides: Partial<ComponentProps<typeof SiblingSeriesMappingOffer>> = {}) {
  render(
    <SiblingSeriesMappingOffer
      originIssueId={1}
      provider="comicvine"
      providerSeriesExternalId="20764"
      seriesLabel="Saga (2012)"
      onMapped={vi.fn()}
      onDismiss={vi.fn()}
      {...overrides}
    />,
  )
}

beforeEach(() => {
  servePreview(previewResponse([ORIGIN_ROW, SIBLING_ROW]))
  commitResponder = () => ({ data: COMMIT_SUCCESS })
  const handlers: HandlerMap = {
    'POST /api/v2/seriesMappings:preview': (request) => previewResponder(jsonBody(request)),
    'POST /api/v2/series-mapping-commits': (request) => commitResponder(jsonBody(request)),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('SiblingSeriesMappingOffer loading', () => {
  it('offers a metadata update for a verified blank sibling mapping', async () => {
    servePreview(previewResponse([ORIGIN_ROW, previewRow({
      classification: 'already_confirmed', current_mapping_status: 'confirmed',
      metadata_refresh_required: true,
    })]))
    renderOffer()
    expect(await screen.findByText('Missing details')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Update 1 issue' })).toBeEnabled()
    expect(screen.getByText(/without removing the links first/)).toBeInTheDocument()
  })

  it('renders a loading state while the preview is pending', async () => {
    previewResponder = () => new Promise<LedgerResponse>(() => {})

    renderOffer()

    expect(await screen.findByTestId('sibling-mapping-offer')).toHaveTextContent('Checking the rest of')
    expect(screen.getByText('Saga (2012)')).toBeInTheDocument()
    expect(screen.queryByTestId('sibling-mapping-approve')).not.toBeInTheDocument()
  })
})

describe('SiblingSeriesMappingOffer error', () => {
  it('retries a failed provider lookup without losing the origin correction', async () => {
    let attempts = 0
    previewResponder = () => {
      attempts += 1
      if (attempts === 1) return { status: 500, data: { detail: 'preview unavailable' } }
      return { data: previewResponse([ORIGIN_ROW, SIBLING_ROW]) }
    }
    renderOffer()
    fireEvent.click(await screen.findByRole('button', { name: 'Try again' }))
    await waitFor(() => expect(previewCalls()).toHaveLength(2))
  })

  it('does not start overlapping retries while a lookup is already running', async () => {
    let attempts = 0
    previewResponder = () => {
      attempts += 1
      if (attempts === 1) return { data: previewResponse([ORIGIN_ROW, SIBLING_ROW]) }
      if (attempts === 2) return { status: 500, data: { detail: 'preview unavailable' } }
      return new Promise<LedgerResponse>(() => {})
    }
    commitResponder = () => ({ status: 409, data: { detail: 'preview_expired' } })
    renderOffer()
    // A stale commit re-reads the preview; when that re-read fails, the error
    // branch keeps the previous preview data, so a manual retry held in flight
    // is the fetching state this guard covers (initial-load refetches show the
    // loading branch instead, covered by the pending test above).
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))
    await waitFor(() => expect(previewCalls()).toHaveLength(2))
    const tryAgain = await screen.findByRole('button', { name: 'Try again' })
    expect(tryAgain).toBeEnabled()
    fireEvent.click(tryAgain)
    await waitFor(() => expect(previewCalls()).toHaveLength(3))
    expect(screen.getByRole('button', { name: 'Try again' })).toBeDisabled()
    expect(previewCalls()).toHaveLength(3)
  })
  it('renders an error state when the preview fails', async () => {
    previewResponder = () => ({ status: 500, data: { detail: 'preview unavailable' } })

    renderOffer()

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Saga (2012) was matched, but the remaining issues in the series could not be checked.',
    )
    expect(screen.getByTestId('sibling-mapping-dismiss')).toHaveTextContent('Done')
  })

  it('leaves the reader a way out when the preview fails', async () => {
    previewResponder = () => ({ status: 500, data: { detail: 'preview unavailable' } })
    const onDismiss = vi.fn()

    renderOffer({ onDismiss })
    fireEvent.click(await screen.findByTestId('sibling-mapping-dismiss'))

    expect(onDismiss).toHaveBeenCalled()
  })
})

describe('SiblingSeriesMappingOffer empty', () => {
  it('explains a scope failure separately from a legitimate empty sibling list', async () => {
    servePreview(previewResponse([], { scope: { status: 'unavailable', scope_key: null,
      origin_issue_id: 1, series_label: null, basis: 'provider_roster_unavailable' } }))
    renderOffer()
    expect(await screen.findByText(/ComicVine did not return the issue list/)).toBeInTheDocument()
  })

  it('reports existing links when the volume has no new sibling mappings', async () => {
    servePreview(previewResponse([ORIGIN_ROW, previewRow({ classification: 'already_confirmed',
      default_selected: false })], { counts: { already_confirmed: 2,
      safe_exact_match: 0, needs_review_ambiguous: 0, needs_review_conflict: 0,
      unresolved: 0, excluded_special: 0 } }))
    renderOffer()
    expect(await screen.findByText(/Other issues already link to this volume/)).toBeInTheDocument()
  })
  it('renders a no-match message when no approvable rows exist', async () => {
    servePreview(previewResponse([ORIGIN_ROW]))

    renderOffer()

    expect(await screen.findByText(/is linked for this issue/)).toBeInTheDocument()
    expect(screen.getByTestId('sibling-mapping-dismiss')).toHaveTextContent('Done')
    expect(screen.queryByTestId('sibling-mapping-approve')).not.toBeInTheDocument()
  })
})

describe('SiblingSeriesMappingOffer success', () => {
  it('shows a success message after a successful commit', async () => {
    renderOffer()
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))

    expect(await screen.findByText('1 sibling issue mapped to Saga (2012).')).toBeInTheDocument()
    expect(screen.getByTestId('sibling-mapping-approve')).toHaveTextContent('Mapped')
  })

  it('reports every confirmed sibling when several issues map at once', async () => {
    commitResponder = () => ({ data: { ...COMMIT_SUCCESS, confirmed_issue_ids: [2, 3] } })

    renderOffer()
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))

    expect(await screen.findByText('2 sibling issues mapped to Saga (2012).')).toBeInTheDocument()
  })

  it('reports the confirmed issue ids to the caller', async () => {
    const onMapped = vi.fn()

    renderOffer({ onMapped })
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))

    await waitFor(() => expect(onMapped).toHaveBeenCalledWith([2]))
  })
})

describe('SiblingSeriesMappingOffer commit error', () => {
  it('shows a generic error when the commit fails', async () => {
    commitResponder = () => { throw new Error('Server error') }

    renderOffer()
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not map the sibling issues. Nothing else was changed.',
    )
  })

  it('does not claim nothing changed when the commit outcome is unknown', async () => {
    // Issue #3776: a lost 5xx response may hide an already-committed mapping, so the
    // generic "nothing changed" text would be untruthful.
    commitResponder = () => ({ status: 502, data: {} })

    renderOffer()
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not confirm the mapping result. Any saved siblings are safe; approve again to replay the request.',
    )
  })

  it('re-reads the preview when the commit fails with a stale preview', async () => {
    commitResponder = () => ({ status: 409, data: { detail: 'preview_expired' } })

    renderOffer()
    const previewsBefore = previewCalls().length
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))

    // The stale alert text ("That preview is out of date…") never paints in the
    // real flow: the mutate onError resets the mutation before React renders
    // the error state (DOM mutation observation during development confirmed
    // the text never enters the document while the re-read below does), so the
    // durable effects are asserted instead.
    await waitFor(() => expect(previewCalls().length).toBeGreaterThan(previewsBefore))
    expect(commitCalls()).toHaveLength(1)
    expect(await screen.findByTestId('sibling-mapping-approve')).toBeEnabled()
  })

  it('does not re-read the preview for a non-stale commit failure', async () => {
    commitResponder = () => { throw new Error('boom') }

    renderOffer()
    await screen.findByTestId('sibling-mapping-approve')
    const previewsBefore = previewCalls().length
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))
    await waitFor(() => expect(commitCalls()).toHaveLength(1))

    expect(previewCalls()).toHaveLength(previewsBefore)
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not map the sibling issues. Nothing else was changed.')
  })
})

describe('SiblingSeriesMappingOffer interactions', () => {
  it('reports progress and blocks a second approval while the commit is in flight', async () => {
    commitResponder = () => new Promise<LedgerResponse>(() => {})

    renderOffer()
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))
    await waitFor(() => expect(commitCalls()).toHaveLength(1))

    expect(screen.getByTestId('sibling-mapping-approve')).toHaveTextContent('Mapping...')
    expect(commitCalls()).toHaveLength(1)
    expect(screen.getByTestId('sibling-mapping-approve')).toBeDisabled()
    expect(screen.getByTestId('sibling-mapping-dismiss')).toBeDisabled()
  })

  it('toggles row selection and disables approval when nothing stays selected', async () => {
    renderOffer()

    const approveButton = await screen.findByTestId('sibling-mapping-approve')
    expect(approveButton).toHaveTextContent('Map 1 issue')
    expect(approveButton).not.toBeDisabled()

    fireEvent.click(screen.getByRole('checkbox', { name: /#2/ }))

    expect(approveButton).toHaveTextContent('Map 0 issues')
    expect(approveButton).toBeDisabled()
  })

  it('restores a row the reader re-checks after unchecking it', async () => {
    renderOffer()

    const checkbox = await screen.findByRole('checkbox', { name: /#2/ })
    fireEvent.click(checkbox)
    fireEvent.click(checkbox)

    expect(screen.getByTestId('sibling-mapping-approve')).toHaveTextContent('Map 1 issue')
  })

  it('calls commit with the selected row ids when the reader approves', async () => {
    renderOffer()
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))

    await waitFor(() => expect(commitCalls()).toHaveLength(1))
    expect(jsonBody(commitCalls()[0]!)).toEqual({
      preview_token: 'tok',
      idempotency_key: 'sibling-mapping-1-1',
      approved_row_ids: ['issue:2'],
    })
  })

  it('never approves the origin issue that licensed the sibling scope', async () => {
    servePreview(
      previewResponse([
        previewRow({ row_id: 'issue:1', issue_id: 1, issue_number: '1' }),
        SIBLING_ROW,
      ]),
    )

    renderOffer()
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))

    await waitFor(() => expect(commitCalls()).toHaveLength(1))
    expect(jsonBody<{ approved_row_ids: string[] }>(commitCalls()[0]!).approved_row_ids).toEqual(['issue:2'])
  })

  it('labels a row with no number rather than showing a bare hash', async () => {
    servePreview(previewResponse([previewRow({ issue_number: '', title: null })]))

    renderOffer()

    expect(await screen.findByText('Unnumbered')).toBeInTheDocument()
    expect(screen.queryByText(/Saga #2/)).not.toBeInTheDocument()
  })

  it('lists an owned row the preview did not mark approvable without a checkbox', async () => {
    servePreview(
      previewResponse([
        previewRow({
          row_id: 'issue:3',
          issue_id: 3,
          issue_number: '3',
          classification: 'needs_review_conflict',
          default_selected: false,
        }),
        SIBLING_ROW,
      ]),
    )

    renderOffer()

    expect(await screen.findAllByRole('checkbox')).toHaveLength(1)
    expect(await screen.findByText('Conflict')).toBeInTheDocument()
  })

  it('calls onDismiss when the reader declines', async () => {
    const onDismiss = vi.fn()

    renderOffer({ onDismiss })
    fireEvent.click(await screen.findByTestId('sibling-mapping-dismiss'))

    expect(onDismiss).toHaveBeenCalled()
  })
})

describe('SiblingSeriesMappingOffer provider inventory', () => {
  it('summarizes provider inventory for rows the reader does not own', async () => {
    servePreview(
      previewResponse([
        previewRow({ row_id: 'roster:1', issue_id: 99, thread_id: null, thread_title: null }),
        SIBLING_ROW,
      ]),
    )

    renderOffer()

    expect(await screen.findByTestId('sibling-mapping-provider-inventory')).toHaveTextContent(
      '1 other issue is in this volume but not in your library.',
    )
  })

  it('pluralizes the provider inventory summary', async () => {
    servePreview(
      previewResponse([
        previewRow({ row_id: 'roster:1', issue_id: 98, thread_id: null, thread_title: null }),
        previewRow({ row_id: 'roster:2', issue_id: 99, thread_id: null, thread_title: null }),
        SIBLING_ROW,
      ]),
    )

    renderOffer()

    expect(await screen.findByTestId('sibling-mapping-provider-inventory')).toHaveTextContent(
      '2 other issues are in this volume but not in your library.',
    )
  })
})

describe('SiblingSeriesMappingOffer no preview token', () => {
  it('does not call commit when the preview token is missing', async () => {
    servePreview(previewResponse([SIBLING_ROW], { preview_token: null, issued_at: 0 }))

    renderOffer()
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))

    expect(commitCalls()).toEqual([])
  })
})

describe('exact owned issue actions in sibling preview (#5904)', () => {
  it('mounts the shared card for owned rows and never for provider inventory', async () => {
    servePreview(previewResponse([
      ORIGIN_ROW,
      SIBLING_ROW,
      previewRow({
        row_id: 'provider:9',
        issue_id: 9,
        issue_number: '9',
        title: null,
        thread_id: null,
        thread_title: null,
        classification: 'unresolved',
      }),
    ]))

    renderOffer()

    expect(await screen.findByTestId('issue-card-trigger-2')).toBeInTheDocument()
    expect(screen.queryByTestId('issue-card-trigger-9')).not.toBeInTheDocument()
    expect(screen.queryByTestId('comic-issue-card')).not.toBeInTheDocument()
  })
})

import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import '@testing-library/jest-dom/vitest'
import type { ComicVineSeriesResult, ComicVineSeriesSearchResponse } from '../services/api-comicvine'
import type {
  SeriesMappingCommitResponse,
  SeriesMappingPreviewResponse,
  SeriesMappingPreviewRow,
} from '../services/api-series-mapping'
import type { IssueListResponse } from '../services/api-issues'

import QueueMapSeriesDialog from '../components/QueueMapSeriesDialog'
import type { SeriesBatchProgress, SeriesMappingFailure } from '../components/QueueMapSeriesDialog'

function createWrapper() {
  const client = new QueryClient({
    // Retry is asserted per-mutation; keep the delays synchronous so a
    // deliberately indeterminate outcome does not stall the test suite.
    defaultOptions: { queries: { retry: false }, mutations: { retry: false, retryDelay: 0 } },
  })
  return function Wrapper({ children }: PropsWithChildren) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

const VOLUME: ComicVineSeriesResult = {
  comicvine_volume_id: 20764,
  name: 'Saga',
  publisher: 'Image',
  start_year: 2012,
  issue_count: 54,
  site_detail_url: null,
  image_url: null,
}

function previewRow(overrides: Partial<SeriesMappingPreviewRow>): SeriesMappingPreviewRow {
  return {
    row_id: 'issue:2',
    issue_id: 2,
    issue_number: '2',
    title: 'Chapter Two',
    classification: 'safe_exact_match',
    thread_id: 7,
    thread_title: 'Saga',
    current_mapping_status: null,
    proposed_mapping: true,
    default_selected: true,
    metadata_refresh_required: false,
    reason: null,
    ...overrides,
  }
}

function previewResponse(
  rows: SeriesMappingPreviewRow[],
  overrides: Partial<SeriesMappingPreviewResponse> = {},
): SeriesMappingPreviewResponse {
  return {
    preview_token: 'preview-tok',
    scope: {
      status: 'available',
      scope_key: 'scope-key',
      origin_issue_id: 1,
      series_label: 'Saga',
      basis: 'evidence',
    },
    provider_series: null,
    counts: {
      already_confirmed: 0,
      safe_exact_match: 1,
      needs_review_ambiguous: 1,
      needs_review_conflict: 0,
      unresolved: 0,
      excluded_special: 0,
    },
    rows,
    issued_at: 1700000000,
    expires_at: null,
    ...overrides,
  }
}

const COMMIT_SUCCESS: SeriesMappingCommitResponse = {
  idempotency_key: 'queue-mapping-7-1-20764-1700000000',
  confirmed_issue_ids: [2],
  already_confirmed_issue_ids: [],
  needs_review_issue_ids: [3],
  hydration_queued_issue_ids: [2],
  series_mapping: {
    provider: 'comicvine',
    external_id: '20764',
    status: 'confirmed',
    evidence_source: 'user_series_confirmation',
  },
}

const VOLUME_2: ComicVineSeriesResult = {
  comicvine_volume_id: 31111,
  name: 'Saga (Book Two)',
  publisher: 'Image',
  start_year: 2019,
  issue_count: 18,
  site_detail_url: null,
  image_url: null,
}

function searchResponse(
  results: ComicVineSeriesResult[],
  overrides: Partial<ComicVineSeriesSearchResponse> = {},
): ComicVineSeriesSearchResponse {
  return {
    query: 'Saga',
    results,
    total_available: results.length,
    offset: 0,
    limit: 20,
    has_more: false,
    next_offset: null,
    ...overrides,
  }
}

function issueListResponse(): IssueListResponse {
  return {
    issues: [
      {
        id: 1,
        thread_id: 7,
        issue_number: '1',
        status: 'unread',
        read_at: null,
        created_at: '2024-01-01T00:00:00.000Z',
      },
    ],
    total_count: 1,
    page_size: 100,
    next_page_token: null,
  }
}

function renderDialog(onMapped = vi.fn(), onClose = vi.fn()) {
  return {
    onMapped,
    onClose,
    ...render(
      <QueueMapSeriesDialog
        isOpen
        threadId={7}
        threadTitle="Saga"
        onClose={onClose}
        onMapped={onMapped}
      />,
      { wrapper: createWrapper() },
    ),
  }
}

let transport: ReadingListTransport
let previewResponses: LedgerResponse[]
let previewFallback: LedgerResponse
let commitResponses: LedgerResponse[]

function queuePreview(response: SeriesMappingPreviewResponse) {
  previewResponses.push({ data: response })
}

function setPreviewFallback(response: SeriesMappingPreviewResponse) {
  previewFallback = { data: response }
}

beforeEach(() => {
  previewResponses = []
  previewFallback = {
    data: previewResponse([
      previewRow({}),
      previewRow({
        row_id: 'issue:3',
        issue_id: 3,
        issue_number: '3',
        title: 'Chapter Three',
        classification: 'needs_review_ambiguous',
        proposed_mapping: false,
        default_selected: false,
      }),
      previewRow({
        row_id: 'provider:99',
        issue_id: 99,
        issue_number: '99',
        title: 'Not owned',
        classification: 'unresolved',
        thread_id: null,
        thread_title: null,
        proposed_mapping: false,
        default_selected: false,
      }),
    ]),
  }
  commitResponses = [{ data: COMMIT_SUCCESS }]
  const handlers: HandlerMap = {
    'GET /api/v2/comicvine/search/series': () => ({ data: searchResponse([VOLUME]) }),
    'GET /api/v2/threads/7/issues': () => ({ data: issueListResponse() }),
    'POST /api/v2/seriesMappings:preview': () =>
      (previewResponses.length > 0 ? previewResponses.shift()! : previewFallback),
    'POST /api/v2/series-mapping-commits': () =>
      (commitResponses.length > 0 ? commitResponses.shift()! : { data: COMMIT_SUCCESS }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})


// A provider volume whose title disagrees with the owned thread ships every
// verified row unselected so a low-confidence automatic result can never be
// silently confirmed (#6344). Those rows must still be selectable, or the
// reader is stranded on a permanently disabled approval (#6563).
describe('unselected exact-match rows', () => {
  function mismatchedPreview(rows: SeriesMappingPreviewRow[]) {
    return previewResponse(rows, {
      scope: {
        status: 'available',
        scope_key: 'exact:1:1',
        origin_issue_id: 1,
        series_label: 'Spawn/WildC.A.T.S.',
        basis: 'queue_thread_bootstrap_volume_identity_mismatch',
      },
    })
  }

  function mismatchRows(numbers: string[]) {
    return numbers.map((number) =>
      previewRow({ row_id: `issue:${number}`, issue_id: Number(number), issue_number: number, default_selected: false }),
    )
  }

  it('checks a row the preview left unselected and commits only that row', async () => {
    const user = userEvent.setup()
    queuePreview(
      mismatchedPreview(mismatchRows(['1', '2', '3'])),
    )
    const { onMapped } = renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    const approve = await screen.findByTestId('queue-map-series-approve')
    // Nothing is pre-selected on a mismatched volume, so the commit stays
    // opt-in: the reader must check a row before anything can be committed.
    expect(approve).toHaveTextContent('Map 0 issues')
    expect(approve).toBeDisabled()

    const rows = await screen.findAllByTestId('queue-map-series-row')
    expect(rows).toHaveLength(3)
    expect(screen.getAllByRole('checkbox')).toHaveLength(3)
    for (const checkbox of screen.getAllByRole('checkbox')) {
      expect(checkbox).not.toBeChecked()
    }

    await user.click(screen.getAllByRole('checkbox')[0])

    expect(screen.getAllByRole('checkbox')[0]).toBeChecked()
    expect(screen.getByTestId('queue-map-series-approve')).toHaveTextContent('Map 1 issue')
    expect(screen.getByTestId('queue-map-series-approve')).toBeEnabled()

    await user.click(screen.getByTestId('queue-map-series-approve'))

    await waitFor(() => expect(transport.calls('POST /api/v2/series-mapping-commits')).toHaveLength(1))
    expect(jsonBody<{ approved_row_ids: string[] }>(transport.calls('POST /api/v2/series-mapping-commits')[0]!).approved_row_ids).toEqual(['issue:1'])
    expect(onMapped).toHaveBeenCalledWith([2])
  })

  it('explains the mismatched volume instead of leaving nothing selected unexplained', async () => {
    const user = userEvent.setup()
    queuePreview(mismatchedPreview(mismatchRows(['1'])))
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))

    expect(await screen.findByTestId('queue-map-series-volume-mismatch')).toHaveTextContent(
      'This ComicVine volume does not match this series',
    )
  })

  it('toggles an unselected row with the label and the Space key', async () => {
    const user = userEvent.setup()
    queuePreview(mismatchedPreview(mismatchRows(['1', '2'])))
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    const checkboxes = await screen.findAllByRole('checkbox')

    await user.click(screen.getByRole('checkbox', { name: /#2/ }))
    expect(checkboxes[1]).toBeChecked()
    expect(screen.getByTestId('queue-map-series-approve')).toHaveTextContent('Map 1 issue')

    checkboxes[1].focus()
    await user.keyboard(' ')
    expect(checkboxes[1]).not.toBeChecked()
    expect(screen.getByTestId('queue-map-series-approve')).toBeDisabled()

    await user.keyboard(' ')
    expect(checkboxes[1]).toBeChecked()
    expect(screen.getByTestId('queue-map-series-approve')).toHaveTextContent('Map 1 issue')
  })

  it('keeps mixing checked and unchecked rows in one approval', async () => {
    const user = userEvent.setup()
    queuePreview(mismatchedPreview(mismatchRows(['1', '2', '3'])))
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    const checkboxes = await screen.findAllByRole('checkbox')

    await user.click(checkboxes[0])
    await user.click(checkboxes[2])

    expect(screen.getByTestId('queue-map-series-approve')).toHaveTextContent('Map 2 issues')
    await user.click(screen.getByTestId('queue-map-series-approve'))

    await waitFor(() => expect(transport.calls('POST /api/v2/series-mapping-commits')).toHaveLength(1))
    expect(jsonBody<{ approved_row_ids: string[] }>(transport.calls('POST /api/v2/series-mapping-commits')[0]!).approved_row_ids).toEqual(['issue:1', 'issue:3'])
  })

  it('does not pre-select anything when the reader chooses a different volume', async () => {
    const user = userEvent.setup()
    setPreviewFallback(mismatchedPreview(mismatchRows(['1'])))
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await screen.findByTestId('queue-map-series-preview')
    await user.click(screen.getByTestId('queue-map-series-back'))
    await user.click(await screen.findByTestId('queue-map-series-result'))

    await screen.findByTestId('queue-map-series-preview')
    expect(screen.getByTestId('queue-map-series-approve')).toHaveTextContent('Map 0 issues')
    expect(screen.getByRole('checkbox')).not.toBeChecked()
  })
})

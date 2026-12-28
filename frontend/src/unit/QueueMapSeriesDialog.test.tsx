import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { MockInstance } from 'vitest'
import { queryKeys } from '../query/queryKeys'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse, RecordedRequest } from '../test/network-budget/requestLedger'
import '@testing-library/jest-dom/vitest'
import type { ComicVineSeriesResult, ComicVineSeriesSearchResponse } from '../services/api-comicvine'
import type {
  SeriesMappingCommitRequest,
  SeriesMappingCommitResponse,
  SeriesMappingPreviewResponse,
  SeriesMappingPreviewRow,
} from '../services/api-series-mapping'
import type { IssueListResponse } from '../services/api-issues'
import QueueMapSeriesDialog from '../components/QueueMapSeriesDialog'
import type { SeriesBatchProgress, SeriesMappingFailure } from '../components/QueueMapSeriesDialog'

let transport: ReadingListTransport
let invalidateQueriesSpy: MockInstance<QueryClient['invalidateQueries']>
let searchResponses: Array<LedgerResponse | Promise<LedgerResponse>>
let searchFallback: LedgerResponse
let searchResponder: ((query: string) => LedgerResponse) | undefined
let listResponses: Array<LedgerResponse | Promise<LedgerResponse>>
let listFallback: LedgerResponse
let previewResponses: Array<LedgerResponse | Promise<LedgerResponse>>
let previewFallback: LedgerResponse
let commitResponses: Array<LedgerResponse | Promise<LedgerResponse>>
let commitFallback: LedgerResponse

type QueuedResponse = LedgerResponse | Promise<LedgerResponse>

function queueSearchOnce(response: ComicVineSeriesSearchResponse) {
  searchResponses.push({ data: response })
}
function setSearchFallback(response: ComicVineSeriesSearchResponse) {
  searchFallback = { data: response }
}
function queuePreview(response: SeriesMappingPreviewResponse) {
  previewResponses.push({ data: response })
}
function setPreviewFallback(response: SeriesMappingPreviewResponse) {
  previewFallback = { data: response }
}
function queueCommit(response: SeriesMappingCommitResponse) {
  commitResponses.push({ data: response })
}
function heldLedger<T>() {
  let resolveFn!: (value: { data: T }) => void
  const promise = new Promise<LedgerResponse>((resolve) => { resolveFn = resolve })
  return { promise, resolve: (data: T) => resolveFn({ data }) }
}
function searchCalls(): RecordedRequest[] {
  return transport.calls('GET /api/v2/comicvine/search/series')
}
function previewCalls(): RecordedRequest[] {
  return transport.calls('POST /api/v2/seriesMappings:preview')
}
function commitCalls(): RecordedRequest[] {
  return transport.calls('POST /api/v2/series-mapping-commits')
}
function commitBody(index: number) {
  return jsonBody<SeriesMappingCommitRequest>(commitCalls()[index]!)
}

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

  beforeEach(() => {
  vi.clearAllMocks()
  invalidateQueriesSpy = vi.spyOn(QueryClient.prototype, 'invalidateQueries')
  searchResponses = []
  setSearchFallback(searchResponse([VOLUME]))
  searchResponder = undefined
  listResponses = []
  listFallback = { data: issueListResponse() }
  previewResponses = []
  setPreviewFallback(
    previewResponse([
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
  )
  commitResponses = []
  commitFallback = { data: COMMIT_SUCCESS }
  const handlers: HandlerMap = {
    'GET /api/v2/comicvine/search/series': (request) => {
      if (searchResponder) return searchResponder(request.query.q?.[0] ?? '')
      return searchResponses.length > 0 ? searchResponses.shift()! : searchFallback
    },
    'GET /api/v2/threads/7/issues': () =>
      (listResponses.length > 0 ? listResponses.shift()! : listFallback),
    'POST /api/v2/seriesMappings:preview': () =>
      (previewResponses.length > 0 ? previewResponses.shift()! : previewFallback),
    'POST /api/v2/series-mapping-commits': () =>
      (commitResponses.length > 0 ? commitResponses.shift()! : commitFallback),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('QueueMapSeriesDialog', () => {
  it.each([
    ['provider_roster_unavailable', 'ComicVine did not return the issue list'],
    ['queue_thread_bootstrap_no_exact_match', 'No issue numbers in this series match'],
    ['queue_thread_bootstrap_volume_identity_mismatch', 'This ComicVine volume does not match this series'],
    ['thread_has_no_issues', 'This series has no tracked issues'],
    ['origin_issue_not_found', 'The issue used to check this series is no longer available'],
    ['origin_issue_without_thread', 'The issue used to check this series is no longer available'],
  ])('explains the unavailable plan for %s', async (basis, message) => {
    setPreviewFallback(previewResponse([], { scope: {
      status: 'unavailable', scope_key: null, origin_issue_id: 1, series_label: null, basis,
    } }))
    renderDialog()
    const volume = await screen.findByTestId('queue-map-series-result')
    await waitFor(() => expect(volume).toBeEnabled())
    await userEvent.click(volume)
    expect(await screen.findByText(new RegExp(message))).toBeInTheDocument()
    expect(screen.queryByTestId('queue-map-series-approve')).not.toBeInTheDocument()
    if (basis === 'provider_roster_unavailable') {
      setPreviewFallback(previewResponse([previewRow({})]))
      await userEvent.click(screen.getByRole('button', { name: 'Try again' }))
      expect(await screen.findByTestId('queue-map-series-approve')).toBeEnabled()
    }
  })

  it('updates missing metadata on a verified existing identity without unlinking it', async () => {
    setPreviewFallback(previewResponse([previewRow({
      classification: 'already_confirmed',
      current_mapping_status: 'confirmed',
      metadata_refresh_required: true,
      default_selected: true,
    })]))
    renderDialog()
    await userEvent.click(await screen.findByTestId('queue-map-series-result'))
    expect(await screen.findByText('Missing details')).toBeInTheDocument()
    expect(screen.getByText(/do not need to remove the links first/)).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Update 1 issue' }))
    await waitFor(() => expect(commitCalls()).toHaveLength(1))
    expect(jsonBody<{ approved_row_ids: string[] }>(commitCalls()[0]!).approved_row_ids).toEqual(['issue:2'])
  })

  it('shows existing links when no new issue needs mapping', async () => {
    setPreviewFallback(previewResponse([previewRow({
      classification: 'already_confirmed', current_mapping_status: 'confirmed',
      default_selected: false,
    })], { counts: { already_confirmed: 1, safe_exact_match: 0, needs_review_ambiguous: 0,
      needs_review_conflict: 0, unresolved: 0, excluded_special: 0 } }))
    renderDialog()
    await userEvent.click(await screen.findByTestId('queue-map-series-result'))
    expect(await screen.findByText(/1 issue already links to this volume/)).toBeInTheDocument()
    expect(screen.queryByText(/could not establish a safe ComicVine match/)).not.toBeInTheDocument()
    expect(screen.getByTestId('queue-map-series-approve')).toBeDisabled()
  })

  it('searches on open and shows the mapping preview after a volume is selected', async () => {
    const user = userEvent.setup()
    renderDialog()

    const result = await screen.findByTestId('queue-map-series-result')
    expect(searchCalls()[0]?.query).toEqual({ q: ['Saga'], limit: ['20'], offset: ['0'] })
    expect(result).toHaveTextContent('Saga')

    await user.click(result)

    const preview = await screen.findByTestId('queue-map-series-preview')
    expect(preview).toBeInTheDocument()
    expect(jsonBody(previewCalls().at(-1)!)).toEqual({
      origin_issue_id: 1,
      provider: 'comicvine',
      provider_series_external_id: '20764',
      scope_mode: 'queue_thread_bootstrap',
    })
    expect(screen.getByTestId('queue-map-series-approve')).toHaveTextContent('Match 1 issue')
    expect(screen.getByText('Needs review')).toBeInTheDocument()
    expect(screen.getByTestId('queue-map-series-provider-inventory')).toHaveTextContent(
      '1 other issue is in this volume but not in your library',
    )
  })

  it('bootstraps a completely unmapped thread with every owned issue selectable', async () => {
    const user = userEvent.setup()
    const ownedRows = [1, 2, 3, 4, 5].map((number) =>
      previewRow({
        row_id: `issue:${number}`,
        issue_id: number,
        issue_number: String(number),
        title: `Chapter ${number}`,
      }),
    )
    setPreviewFallback(previewResponse(ownedRows))
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await screen.findByTestId('queue-map-series-preview')

    expect(jsonBody(previewCalls().at(-1)!)).toMatchObject({ scope_mode: 'queue_thread_bootstrap' })
    // The reported bug: the approval button read "Match 0 issues" for a matching miniseries.
    expect(screen.getByTestId('queue-map-series-approve')).toHaveTextContent('Match 5 issues')
    expect(screen.getByTestId('queue-map-series-approve')).toHaveClass('text-[var(--theme-primary-action-text)]')
    expect(screen.queryByTestId('queue-map-series-provider-inventory')).not.toBeInTheDocument()
  })

  it('commits only safe exact rows and refreshes the Queue without a reload', async () => {
    const user = userEvent.setup()
    const { onMapped } = renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))

    await waitFor(() => expect(commitCalls()).toHaveLength(1))
    expect(commitBody(0)).toEqual({
      preview_token: 'preview-tok',
      idempotency_key: 'queue-mapping-7-1-20764-1700000000',
      approved_row_ids: ['issue:2'],
    })
    expect(await screen.findByRole('status')).toHaveTextContent('1 issue matched to Saga')
    expect(onMapped).toHaveBeenCalledWith([2])
    expect(invalidateQueriesSpy).toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
    expect(invalidateQueriesSpy).toHaveBeenCalledWith({ queryKey: queryKeys.creators.showcase(), exact: true })
  })

  it('cancels without committing when the reader dismisses the preview', async () => {
    const user = userEvent.setup()
    const { onClose } = renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await screen.findByTestId('queue-map-series-preview')
    await user.click(screen.getByTestId('queue-map-series-dismiss'))

    expect(onClose).toHaveBeenCalledTimes(1)
    expect(commitCalls()).toEqual([])
    expect(invalidateQueriesSpy).not.toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
  })

  it('reports a provider search failure without closing the dialog', async () => {
    const user = userEvent.setup()
    searchFallback = { status: 500, data: { detail: 'boom' } }
    const { onClose } = renderDialog()

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Failed to search ComicVine. Please try again.',
    )
    expect(onClose).not.toHaveBeenCalled()

    setSearchFallback(searchResponse([VOLUME]))
    await user.type(screen.getByTestId('queue-map-series-search-input'), '!')
    expect((await screen.findAllByTestId('queue-map-series-result')).length).toBeGreaterThan(0)
  })

  it('reports a preview failure with a way out and no mutation', async () => {
    const user = userEvent.setup()
    previewResponses.push({ status: 500, data: { detail: 'preview down' } })
    const { onClose } = renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))

    expect(await screen.findByText('The ComicVine match plan could not be loaded. Nothing was changed.')).toBeInTheDocument()
    expect(screen.getByTestId('queue-map-series-retry')).toHaveTextContent('Try again')
    expect(screen.getByTestId('queue-map-series-retry')).toHaveClass('text-[var(--theme-primary-action-text)]')
    await user.click(screen.getByTestId('queue-map-series-dismiss'))
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(commitCalls()).toEqual([])
  })

  it('lets the reader retry the same volume after a preview failure', async () => {
    const user = userEvent.setup()
    // The first attempt fails (e.g. a transient provider outage); the retry must
    // re-request the same volume and render its plan instead of forcing a different one.
    previewResponses.push({ status: 500, data: { detail: 'preview down' } })
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await screen.findByText('The ComicVine match plan could not be loaded. Nothing was changed.')

    await user.click(screen.getByTestId('queue-map-series-retry'))

    expect(await screen.findByTestId('queue-map-series-preview')).toBeInTheDocument()
    expect(await screen.findByTestId('queue-map-series-approve')).toHaveTextContent('Match 1 issue')
    expect(previewCalls()).toHaveLength(2)
    expect(jsonBody(previewCalls().at(-1)!)).toEqual({
      origin_issue_id: 1,
      provider: 'comicvine',
      provider_series_external_id: '20764',
      scope_mode: 'queue_thread_bootstrap',
    })
    expect(commitCalls()).toEqual([])
  })

  it('reports review-needed rows without making them approvable', async () => {
    const user = userEvent.setup()
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))

    const rows = await screen.findAllByTestId('queue-map-series-row')
    const reviewRow = rows.find((row) => row.dataset.classification === 'needs_review_ambiguous')
    expect(reviewRow).toBeDefined()
    expect(reviewRow!.querySelector('input[type="checkbox"]')).toBeNull()
    expect(reviewRow!).toHaveTextContent('Needs review')
  })

  it('reports an unavailable scope as a normal outcome with a way out', async () => {
    const user = userEvent.setup()
    queuePreview(
      previewResponse([], {
        preview_token: null,
        scope: {
          status: 'unavailable',
          scope_key: null,
          origin_issue_id: 1,
          series_label: null,
          basis: 'insufficient_non_thread_evidence',
        },
        counts: {
          already_confirmed: 0,
          safe_exact_match: 0,
          needs_review_ambiguous: 0,
          needs_review_conflict: 0,
          unresolved: 0,
          excluded_special: 0,
        },
        rows: [],
      }),
    )
    const { onClose } = renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))

    expect(await screen.findByText(/could not establish a safe ComicVine match/)).toBeInTheDocument()
    await user.click(screen.getByTestId('queue-map-series-dismiss'))
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(commitCalls()).toEqual([])
  })

  it('explains when the series has no tracked issues to match', async () => {
    listFallback = { data: {
      issues: [],
      total_count: 0,
      page_size: 100,
      next_page_token: null,
    } }
    renderDialog()

    expect(await screen.findByText('This series has no tracked issues to match.')).toBeInTheDocument()
  })

  it('does not search when the thread title has no usable text', async () => {
    render(
      <QueueMapSeriesDialog
        isOpen
        threadId={7}
        threadTitle=""
        onClose={vi.fn()}
        onMapped={vi.fn()}
      />,
      { wrapper: createWrapper() },
    )

    expect(searchCalls()).toEqual([])
    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue('')
  })

  it('shows a searching indicator and ignores a stale response that resolves later', async () => {
    const user = userEvent.setup()
    const heldSearch = heldLedger<ComicVineSeriesSearchResponse>()
    searchResponses.push(heldSearch.promise, { data: searchResponse([VOLUME]) })
    renderDialog()

    expect(await screen.findByLabelText('Searching')).toBeInTheDocument()

    await user.type(screen.getByTestId('queue-map-series-search-input'), '!')
    await waitFor(() => expect(searchCalls()).toHaveLength(2))
    expect(await screen.findAllByTestId('queue-map-series-result')).toHaveLength(1)

    heldSearch.resolve(
      searchResponse([
        VOLUME,
        { ...VOLUME_2, comicvine_volume_id: 99999, name: 'Stale Volume' },
      ]),
    )
    await waitFor(() => expect(searchCalls()).toHaveLength(2))
    expect(screen.queryByText('Stale Volume')).not.toBeInTheDocument()
    expect(await screen.findAllByTestId('queue-map-series-result')).toHaveLength(1)
  })

  it('loads more results and deduplicates volumes already listed', async () => {
    const user = userEvent.setup()
    queueSearchOnce(
      searchResponse([VOLUME], { has_more: true, next_offset: 20 }),
    )
    queueSearchOnce(
      searchResponse([VOLUME], { has_more: true, next_offset: 20 }),
    )
    queueSearchOnce(
      searchResponse([VOLUME, VOLUME_2], { offset: 20, has_more: false, next_offset: null }),
    )
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-back'))
    await screen.findByTestId('queue-map-series-result')

    await user.click(screen.getByTestId('queue-map-series-load-more'))

    expect(searchCalls().at(-1)?.query).toEqual({ q: ['Saga'], limit: ['20'], offset: ['20'], issue_id: ['1'] })
    expect(await screen.findAllByTestId('queue-map-series-result')).toHaveLength(2)
    expect(screen.getByText('Saga (Book Two)')).toBeInTheDocument()
    expect(screen.queryByTestId('queue-map-series-load-more')).not.toBeInTheDocument()
  })

  it('disables the load more button while a search is in flight', async () => {
    const user = userEvent.setup()
    queueSearchOnce(
      searchResponse([VOLUME], { has_more: true, next_offset: 20 }),
    )
    const heldSecond = heldLedger<ComicVineSeriesSearchResponse>()
    searchResponses.push(heldSecond.promise)
    renderDialog()

    await screen.findByTestId('queue-map-series-result')

    await user.type(screen.getByTestId('queue-map-series-search-input'), '!')
    await waitFor(() => expect(searchCalls()).toHaveLength(2))

    const loadMore = screen.getByTestId('queue-map-series-load-more')
    expect(loadMore).toHaveTextContent('Loading...')
    expect(loadMore).toBeDisabled()
    fireEvent.click(loadMore)
    expect(searchCalls()).toHaveLength(2)

    heldSecond.resolve(searchResponse([VOLUME_2], { has_more: false, next_offset: null }))
    expect(await screen.findByText('Saga (Book Two)')).toBeInTheDocument()
    expect(screen.queryByTestId('queue-map-series-load-more')).not.toBeInTheDocument()
  })

  it('clears the results when the search text is emptied', async () => {
    const user = userEvent.setup()
    renderDialog()

    await screen.findByTestId('queue-map-series-result')
    await user.clear(screen.getByTestId('queue-map-series-search-input'))

    expect(screen.queryByTestId('queue-map-series-result')).not.toBeInTheDocument()
    expect(screen.queryByText('No volumes matched that search.')).not.toBeInTheDocument()
    expect(screen.queryByTestId('queue-map-series-load-more')).not.toBeInTheDocument()
  })

  it('shows an empty-results message when no volumes match', async () => {
    queueSearchOnce(searchResponse([]))
    queueSearchOnce(searchResponse([]))
    renderDialog()

    expect(await screen.findByText('No volumes matched that search.')).toBeInTheDocument()
    expect(screen.queryByTestId('queue-map-series-result')).not.toBeInTheDocument()
  })

  it('returns to search and re-previews when choosing a different volume', async () => {
    const user = userEvent.setup()
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await screen.findByTestId('queue-map-series-preview')

    await user.click(screen.getByTestId('queue-map-series-back'))
    expect(screen.getByTestId('queue-map-series-search-input')).toBeInTheDocument()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await screen.findByTestId('queue-map-series-preview')

    expect(previewCalls()).toHaveLength(2)
  })

  it('approves a second volume with its own idempotency key', async () => {
    // Greptile #4126 finding 3: after approving one volume for a series, the
    // reader must be able to return and approve a different volume instead of
    // replaying the first approval.
    const user = userEvent.setup()
    searchResponder = (query: string) => ({
      data: query === 'Saga Two'
        ? searchResponse([VOLUME_2], { query })
        : searchResponse([VOLUME], { query }),
    })
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))
    await waitFor(() => expect(commitCalls()).toHaveLength(1))
    expect(commitBody(0)).toMatchObject({
      idempotency_key: 'queue-mapping-7-1-20764-1700000000',
    })

    await user.click(screen.getByTestId('queue-map-series-back'))
    const search = screen.getByTestId('queue-map-series-search-input')
    await user.clear(search)
    await user.type(search, 'Saga Two')

    await user.click(await screen.findByRole('button', { name: /Saga \(Book Two\)/ }))
    // The first successful commit must not hide approval or leave its success
    // notice attached to the second ComicVine volume.
    expect(await screen.findByTestId('queue-map-series-approve')).toBeEnabled()
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
    await user.click(screen.getByTestId('queue-map-series-approve'))
    await waitFor(() => expect(commitCalls()).toHaveLength(2))
    expect(commitBody(1)).toMatchObject({
      idempotency_key: 'queue-mapping-7-1-31111-1700000000',
    })
  })

  it('unchecks and rechecks safe rows, updating the approval count', async () => {
    const user = userEvent.setup()
    queuePreview(
      previewResponse([
        previewRow({}),
        previewRow({
          row_id: 'issue:3',
          issue_id: 3,
          issue_number: '3',
          title: 'Chapter Three',
        }),
      ]),
    )
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    const approve = await screen.findByTestId('queue-map-series-approve')
    expect(approve).toHaveTextContent('Match 2 issues')

    const checkboxes = screen.getAllByRole('checkbox')
    expect(checkboxes).toHaveLength(2)

    await user.click(checkboxes[0])
    expect(screen.getByTestId('queue-map-series-approve')).toHaveTextContent('Match 1 issue')
    expect(screen.getByTestId('queue-map-series-approve')).not.toBeDisabled()

    await user.click(screen.getAllByRole('checkbox')[1])
    expect(screen.getByTestId('queue-map-series-approve')).toBeDisabled()

    await user.click(screen.getAllByRole('checkbox')[0])
    await user.click(screen.getAllByRole('checkbox')[1])
    expect(screen.getByTestId('queue-map-series-approve')).toHaveTextContent('Match 2 issues')
  })

  it('labels rows without an issue number as Unnumbered and omits missing titles', async () => {
    const user = userEvent.setup()
    queuePreview(
      previewResponse([
        previewRow({ issue_number: '', title: null }),
      ]),
    )
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))

    const row = await screen.findByTestId('queue-map-series-row')
    expect(row).toHaveTextContent('Unnumbered')
    expect(row).not.toHaveTextContent('Chapter Two')
  })

  it('omits meta text when the volume has no publisher, year, or issue count', async () => {
    const bareVolume = searchResponse([
      { ...VOLUME, publisher: null, start_year: null, issue_count: null },
    ])
    queueSearchOnce(bareVolume)
    queueSearchOnce(bareVolume)
    renderDialog()

    const result = await screen.findByRole('button', { name: 'Saga' })
    expect(result).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Image/ })).not.toBeInTheDocument()
  })

  it('disables volume selection when the origin issue fails to load', async () => {
    listResponses.push({ status: 500, data: { detail: 'origin down' } })
    renderDialog()

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'This series could not be loaded for a ComicVine match. Please try again.',
    )
    expect(screen.getByTestId('queue-map-series-result')).toBeDisabled()
  })

  it('reports a generic commit failure without refreshing the Queue', async () => {
    const user = userEvent.setup()
    commitResponses.push({ status: 400, data: { detail: 'commit failed' } })
    const { onMapped } = renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not match the series. Nothing was changed.',
    )
    expect(onMapped).not.toHaveBeenCalled()
    expect(invalidateQueriesSpy).not.toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
  })

  it('distinguishes a refused commit from a committed mapping whose follow-up hydration failed', async () => {
    // #5170: a definitive 4xx refusal leaves the series unmapped; a successful
    // commit whose post-commit cache/hydration refresh fails is still mapped.
    // The dialog must never report the second case as "Nothing was changed".
    const user = userEvent.setup()

    commitResponses.push({ status: 422, data: { detail: 'invalid_approved_row' } })
    const refused = renderDialog()
    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not match the series. Nothing was changed.',
    )
    expect(refused.onMapped).not.toHaveBeenCalled()
    refused.unmount()

    invalidateQueriesSpy.mockRejectedValueOnce(new Error('hydration refresh failed'))
    const saved = renderDialog()
    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))

    expect(await screen.findByRole('status')).toHaveTextContent('1 issue matched to Saga')
    expect(saved.onMapped).toHaveBeenCalledWith([2])
    expect(screen.queryByText('Could not match the series. Nothing was changed.')).not.toBeInTheDocument()
    // The follow-up refresh was still attempted; only the commit result won.
    expect(invalidateQueriesSpy).toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
  })

  it('retries a lost commit response and accepts the replayed success', async () => {
    // Issue #3776 / Greptile #4126: a lost response may hide an already-committed
    // mapping. The idempotency key makes a replay safe, so the reader should not
    // be told to map again when the retry can confirm the result.
    const user = userEvent.setup()
    commitResponses.push({ status: 504, data: {} }, { data: COMMIT_SUCCESS })
    const { onMapped } = renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))

    expect(await screen.findByRole('status')).toHaveTextContent('1 issue matched to Saga')
    expect(commitCalls()).toHaveLength(2)
    // A gateway timeout may occur after the server has committed. Replay the
    // complete request unchanged, especially its preview and idempotency key.
    expect(commitBody(0)).toEqual({
      preview_token: 'preview-tok',
      idempotency_key: 'queue-mapping-7-1-20764-1700000000',
      approved_row_ids: ['issue:2'],
    })
    expect(commitBody(1)).toEqual(commitBody(0))
    expect(onMapped).toHaveBeenCalledWith([2])
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })

  it('does not claim nothing changed when the commit outcome is unknown', async () => {
    // Issue #3776: a lost 5xx response may hide an already-committed mapping.
    // Every retry fails too, so the dialog must surface the unknown outcome.
    const user = userEvent.setup()
    commitFallback = { status: 504, data: {} }
    const { onMapped } = renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not confirm the ComicVine match result. Any saved matches are safe; match again to replay the request.',
    )
    expect(commitCalls()).toHaveLength(4)
    // Three automatic replays exhaust the retry budget; a subsequent manual
    // approval must still use the original key to confirm an unknown save.
    const originalRequest = commitBody(0)
    for (const request of commitCalls()) {
      expect(jsonBody(request)).toEqual(originalRequest)
    }
    expect(onMapped).not.toHaveBeenCalled()
    expect(invalidateQueriesSpy).not.toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })

    queueCommit(COMMIT_SUCCESS)
    await user.click(screen.getByTestId('queue-map-series-approve'))
    expect(await screen.findByRole('status')).toHaveTextContent('1 issue matched to Saga')
    expect(commitCalls()).toHaveLength(5)
    expect(commitBody(4)).toEqual(originalRequest)
    expect(onMapped).toHaveBeenCalledWith([2])
  })

  it('re-reads the plan when the commit reports a stale preview', async () => {
    const user = userEvent.setup()
    commitResponses.push({ status: 409, data: { detail: 'preview_expired' } })
    const { onMapped } = renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))

    await waitFor(() => expect(previewCalls()).toHaveLength(2))
    // A 409 is a definitive refusal, not an indeterminate outcome: the commit
    // must not be replayed against a preview the server already rejected.
    expect(commitCalls()).toHaveLength(1)
    expect(onMapped).not.toHaveBeenCalled()
    expect(invalidateQueriesSpy).not.toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
  })

  it('uses plural wording when multiple issues map and some still need review', async () => {
    const user = userEvent.setup()
    commitResponses.push({ data: {
      ...COMMIT_SUCCESS,
      confirmed_issue_ids: [2, 3],
      needs_review_issue_ids: [4, 5],
      hydration_queued_issue_ids: [2, 3],
    } })
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))

    expect(await screen.findByRole('status')).toHaveTextContent('2 issues matched to Saga')
    expect(screen.getByRole('status')).toHaveTextContent('2 unresolved and left for review.')
    expect(screen.getByTestId('queue-map-series-dismiss')).toHaveTextContent('Done')
    expect(screen.queryByTestId('queue-map-series-approve')).not.toBeInTheDocument()
  })

  it('does not mention review when nothing is left for review', async () => {
    const user = userEvent.setup()
    commitResponses.push({ data: {
      ...COMMIT_SUCCESS,
      needs_review_issue_ids: [],
      hydration_queued_issue_ids: [2],
    } })
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))

    expect(await screen.findByRole('status')).toHaveTextContent('1 issue matched to Saga')
    expect(screen.queryByText(/still need/)).not.toBeInTheDocument()
  })

  it('explains when the volume has no exact matches for owned issues', async () => {
    const user = userEvent.setup()
    queuePreview(
      previewResponse([
        previewRow({
          row_id: 'issue:3',
          issue_id: 3,
          issue_number: '3',
          title: 'Chapter Three',
          classification: 'needs_review_ambiguous',
          proposed_mapping: false,
          default_selected: false,
        }),
      ]),
    )
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))

    expect(await screen.findByText(/No exact matches for your issues in this volume/)).toBeInTheDocument()
    expect(screen.getByTestId('queue-map-series-approve')).toBeDisabled()
  })

  it('shows a pending state while the commit is in flight', async () => {
    const user = userEvent.setup()
    const heldCommit = heldLedger<SeriesMappingCommitResponse>()
    commitResponses.push(heldCommit.promise)
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))
    await user.click(await screen.findByTestId('queue-map-series-approve'))

    expect(await screen.findByRole('button', { name: 'Matching...' })).toBeInTheDocument()
    expect(screen.getByTestId('queue-map-series-dismiss')).toBeDisabled()

    heldCommit.resolve(COMMIT_SUCCESS)
    expect(await screen.findByRole('status')).toHaveTextContent('1 issue matched to Saga')
  })

  it('counts provider inventory in plural when several rows are not owned', async () => {
    const user = userEvent.setup()
    queuePreview(
      previewResponse([
        previewRow({}),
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
        previewRow({
          row_id: 'provider:100',
          issue_id: 100,
          issue_number: '100',
          title: 'Also not owned',
          classification: 'unresolved',
          thread_id: null,
          thread_title: null,
          proposed_mapping: false,
          default_selected: false,
        }),
      ]),
    )
    renderDialog()

    await user.click(await screen.findByTestId('queue-map-series-result'))

    expect(await screen.findByTestId('queue-map-series-provider-inventory')).toHaveTextContent(
      '2 other issues are in this volume but not in your library',
    )
  })

  // Bulk-run reporting (issue #3922): a series that could not be mapped in this
  // pass has to be distinguishable from one the reader deliberately skipped.
  describe('bulk run reporting', () => {
    interface BulkSeriesDialogOverrides {
      isOpen?: boolean
      threadId?: number
      threadTitle?: string
      onClose?: () => void
      onMapped?: (confirmedIssueIds: number[]) => void
      onSkip?: () => void
      onFailed?: (reason: SeriesMappingFailure) => void
      batchProgress?: SeriesBatchProgress
      onFinishBatch?: () => void
    }

    function renderBulkSeriesDialog(overrides: BulkSeriesDialogOverrides = {}) {
      const onSkip = vi.fn()
      const onFailed = vi.fn()
      const onFinishBatch = vi.fn()
      const props = {
        isOpen: true,
        threadId: 7,
        threadTitle: 'Saga',
        onClose: vi.fn(),
        onMapped: vi.fn(),
        onSkip,
        onFailed,
        onFinishBatch,
        batchProgress: { position: 3, total: 44, mapped: 2, skipped: 1, failed: 0 },
        ...overrides,
      }
      return {
        onSkip,
        onFailed,
        onFinishBatch,
        ...render(<QueueMapSeriesDialog {...props} />, { wrapper: createWrapper() }),
      }
    }

    it('shows the batch position and running counts on the step', () => {
      renderBulkSeriesDialog()

      expect(screen.getByTestId('queue-map-series-batch-progress')).toHaveTextContent(
        'Series 3 of 44',
      )
      expect(screen.getByTestId('queue-map-series-batch-counts')).toHaveTextContent(
        '2 matched · 1 skipped · 0 failed',
      )
    })

    it('ends a long batch early from the finish action', () => {
      const { onFinishBatch } = renderBulkSeriesDialog()

      fireEvent.click(screen.getByTestId('queue-map-series-finish-batch'))

      expect(onFinishBatch).toHaveBeenCalledTimes(1)
    })

    it('reports a failure when the series cannot be loaded for mapping', async () => {
      const user = userEvent.setup()
      listResponses.push({ status: 500, data: { detail: 'origin down' } })
      const { onSkip, onFailed } = renderBulkSeriesDialog()

      expect(await screen.findByRole('alert')).toHaveTextContent(
        'This series could not be loaded for a ComicVine match.',
      )
      const advance = screen.getByTestId('queue-map-series-skip')
      expect(advance).toHaveTextContent('Could not match — skip this series')
      await user.click(advance)

      expect(onFailed).toHaveBeenCalledWith('origin_unavailable')
      expect(onSkip).not.toHaveBeenCalled()
    })

    it('reports a failure when the series tracks no issues', async () => {
      const user = userEvent.setup()
      listFallback = { data: {
        issues: [],
        total_count: 0,
        page_size: 100,
        next_page_token: null,
      } }
      const { onSkip, onFailed } = renderBulkSeriesDialog()

      expect(
        await screen.findByText('This series has no tracked issues to match.'),
      ).toBeInTheDocument()
      await user.click(screen.getByTestId('queue-map-series-skip'))

      expect(onFailed).toHaveBeenCalledWith('no_tracked_issues')
      expect(onSkip).not.toHaveBeenCalled()
    })

    it('reports a failure when the mapping plan cannot be loaded', async () => {
      const user = userEvent.setup()
      previewResponses.push({ status: 500, data: { detail: 'preview down' } })
      const { onSkip, onFailed } = renderBulkSeriesDialog()

      await user.click(await screen.findByTestId('queue-map-series-result'))
      expect(
        await screen.findByText('The ComicVine match plan could not be loaded. Nothing was changed.'),
      ).toBeInTheDocument()

      const advance = screen.getByTestId('queue-map-series-skip')
      expect(advance).toHaveTextContent('Could not match — skip this series')
      await user.click(advance)

      expect(onFailed).toHaveBeenCalledWith('preview_unavailable')
      expect(onSkip).not.toHaveBeenCalled()
    })

    it('reports a failure when the mapping commit is refused', async () => {
      const user = userEvent.setup()
      commitResponses.push({ status: 400, data: { detail: 'commit failed' } })
      const { onSkip, onFailed } = renderBulkSeriesDialog()

      await user.click(await screen.findByTestId('queue-map-series-result'))
      await user.click(await screen.findByTestId('queue-map-series-approve'))
      expect(await screen.findByRole('alert')).toHaveTextContent(
        'Could not match the series. Nothing was changed.',
      )

      await user.click(screen.getByTestId('queue-map-series-skip'))

      expect(onFailed).toHaveBeenCalledWith('commit_failed')
      expect(onSkip).not.toHaveBeenCalled()
    })

    it('reports an unconfirmed commit outcome for review instead of a failure', async () => {
      // A lost response may hide an already-committed mapping (issue #3776), so
      // the bulk run must not report the series as a failed save. Every retry
      // fails too, so the unknown outcome reaches the review path.
      const user = userEvent.setup()
      commitFallback = { status: 504, data: {} }
      const { onSkip, onFailed } = renderBulkSeriesDialog()

      await user.click(await screen.findByTestId('queue-map-series-result'))
      await user.click(await screen.findByTestId('queue-map-series-approve'))
      expect(await screen.findByRole('alert')).toHaveTextContent(
        'Could not confirm the ComicVine match result. Any saved matches are safe; match again to replay the request.',
      )

      const advance = screen.getByTestId('queue-map-series-skip')
      expect(advance).toHaveTextContent('Could not confirm — leave for review')
      await user.click(advance)

      expect(onFailed).toHaveBeenCalledWith('commit_outcome_unknown')
      expect(onSkip).not.toHaveBeenCalled()
    })

    it('keeps a stale preview in the review path instead of failing the series', async () => {
      const user = userEvent.setup()
      commitResponses.push({ status: 409, data: { detail: 'preview_expired' } })
      const { onSkip, onFailed } = renderBulkSeriesDialog()

      await user.click(await screen.findByTestId('queue-map-series-result'))
      await user.click(await screen.findByTestId('queue-map-series-approve'))
      await waitFor(() => expect(commitCalls()).toHaveLength(1))

      // The series is still mapable (the dialog re-reads the plan), so advancing
      // from here is a deliberate review skip rather than a failure.
      const advance = screen.getByTestId('queue-map-series-skip')
      expect(advance).toHaveTextContent('Skip / needs review')
      await user.click(advance)

      expect(onSkip).toHaveBeenCalledTimes(1)
      expect(onFailed).not.toHaveBeenCalled()
    })

    it('offers no advance action to a single-series reader', () => {
      renderDialog()

      expect(screen.queryByTestId('queue-map-series-skip')).not.toBeInTheDocument()
      expect(screen.queryByTestId('queue-map-series-batch-progress')).not.toBeInTheDocument()
    })
  })
})

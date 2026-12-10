import { render } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren, ReactNode } from 'react'
import { vi } from 'vitest'
import type { ComicVineSeriesResult, ComicVineSeriesSearchResponse } from '../services/api-comicvine'
import { seriesMappingApi } from '../services/api-series-mapping'
import type {
  SeriesMappingCommitResponse,
  SeriesMappingPreviewResponse,
  SeriesMappingPreviewRow,
} from '../services/api-series-mapping'
import { comicVineApi } from '../services/api-comicvine'
import { issuesApi } from '../services/api-issues'
import type { IssueListResponse } from '../services/api-issues'

const { searchSeriesSpy } = vi.hoisted(() => ({ searchSeriesSpy: vi.fn() }))
const { listIssuesSpy } = vi.hoisted(() => ({ listIssuesSpy: vi.fn() }))
const { previewSpy, commitSpy } = vi.hoisted(() => ({ previewSpy: vi.fn(), commitSpy: vi.fn() }))
const { invalidateQueueSpy, clearIntelligenceManySpy } = vi.hoisted(() => ({
  invalidateQueueSpy: vi.fn(),
  clearIntelligenceManySpy: vi.fn(),
}))

export { invalidateQueueSpy, clearIntelligenceManySpy }

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: { searchSeries: searchSeriesSpy },
}))

vi.mock('../services/api-issues', () => ({
  issuesApi: { list: listIssuesSpy },
}))

vi.mock('../services/api-series-mapping', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-series-mapping')>()
  return {
    ...actual,
    seriesMappingApi: { preview: previewSpy, commit: commitSpy },
  }
})

vi.mock('../query/cacheEffects', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../query/cacheEffects')>()
  return {
    ...actual,
    invalidateAfterQueueMutation: invalidateQueueSpy,
    clearComicVineIssueIntelligenceMany: clearIntelligenceManySpy,
  }
})

vi.mock('../components/Modal', () => ({
  default: ({
    isOpen,
    title,
    children,
  }: {
    isOpen: boolean
    title: string
    children: ReactNode
  }) => (isOpen ? (
    <div role="dialog">
      <h2>{title}</h2>
      {children}
    </div>
  ) : null),
}))

import QueueMapSeriesDialog from '../components/QueueMapSeriesDialog'

export const mockedSearchSeries = vi.mocked(comicVineApi.searchSeries)
export const mockedListIssues = vi.mocked(issuesApi.list)
export const mockedPreview = vi.mocked(seriesMappingApi.preview)
export const mockedCommit = vi.mocked(seriesMappingApi.commit)

export function createWrapper() {
  const client = new QueryClient({
    // Retry is asserted per-mutation; keep the delays synchronous so a
    // deliberately indeterminate outcome does not stall the test suite.
    defaultOptions: { queries: { retry: false }, mutations: { retry: false, retryDelay: 0 } },
  })
  return function Wrapper({ children }: PropsWithChildren) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

export const VOLUME: ComicVineSeriesResult = {
  comicvine_volume_id: 20764,
  name: 'Saga',
  publisher: 'Image',
  start_year: 2012,
  issue_count: 54,
  site_detail_url: null,
  image_url: null,
}

export function previewRow(overrides: Partial<SeriesMappingPreviewRow>): SeriesMappingPreviewRow {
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

export function previewResponse(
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

export const COMMIT_SUCCESS: SeriesMappingCommitResponse = {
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

export const VOLUME_2: ComicVineSeriesResult = {
  comicvine_volume_id: 31111,
  name: 'Saga (Book Two)',
  publisher: 'Image',
  start_year: 2019,
  issue_count: 18,
  site_detail_url: null,
  image_url: null,
}

export function searchResponse(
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

export function issueListResponse(): IssueListResponse {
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

export function renderDialog(onMapped = vi.fn(), onClose = vi.fn()) {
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

/** Restore the default provider, origin and preview responses between tests. */
export function resetQueueMapSeriesDialogMocks() {
  // reset (not clear) so unconsumed one-time implementations queued by any
  // earlier failed test cannot leak into the next test's mocked responses.
  vi.resetAllMocks()
  mockedSearchSeries.mockResolvedValue(searchResponse([VOLUME]))
  mockedListIssues.mockResolvedValue(issueListResponse())
  mockedPreview.mockResolvedValue(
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
  mockedCommit.mockResolvedValue(COMMIT_SUCCESS)
}

import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren, ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import '@testing-library/jest-dom/vitest'
import type { ComicVineSeriesResult } from '../services/api-comicvine'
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

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: { searchSeries: searchSeriesSpy },
}))

vi.mock('../services/api-issues', () => ({
  issuesApi: { list: listIssuesSpy },
}))

vi.mock('../services/api-series-mapping', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-series-mapping')>()
  return { ...actual, seriesMappingApi: { preview: previewSpy, commit: commitSpy } }
})

vi.mock('../query/cacheEffects', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../query/cacheEffects')>()
  return {
    ...actual,
    invalidateAfterQueueMutation: vi.fn(),
    clearComicVineIssueIntelligenceMany: vi.fn(),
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

const mockedSearchSeries = vi.mocked(comicVineApi.searchSeries)
const mockedListIssues = vi.mocked(issuesApi.list)
const mockedPreview = vi.mocked(seriesMappingApi.preview)
const mockedCommit = vi.mocked(seriesMappingApi.commit)

function createWrapper() {
  const client = new QueryClient({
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

const COMMIT_SUCCESS: SeriesMappingCommitResponse = {
  idempotency_key: 'queue-mapping-7-1-20764-1700000000',
  confirmed_issue_ids: [2],
  already_confirmed_issue_ids: [],
  needs_review_issue_ids: [],
  hydration_queued_issue_ids: [2],
  series_mapping: {
    provider: 'comicvine',
    external_id: '20764',
    status: 'confirmed',
    evidence_source: 'user_series_confirmation',
  },
}

function renderAdoptionDialog(threadTitle: string) {
  return render(
    <QueueMapSeriesDialog
      isOpen
      threadId={7}
      threadTitle={threadTitle}
      onClose={vi.fn()}
      onMapped={vi.fn()}
    />,
    { wrapper: createWrapper() },
  )
}

beforeEach(() => {
  vi.resetAllMocks()
  mockedSearchSeries.mockResolvedValue({
    query: 'Saga',
    results: [VOLUME],
    total_available: 1,
    offset: 0,
    limit: 20,
    has_more: false,
    next_offset: null,
  })
  mockedListIssues.mockResolvedValue(issueListResponse())
  mockedPreview.mockResolvedValue(previewResponse([previewRow({})]))
  mockedCommit.mockResolvedValue(COMMIT_SUCCESS)
})

describe('QueueMapSeriesDialog adoption titles (#6259)', () => {
  it('strips CBL adoption decorations from the initial volume search', async () => {
    renderAdoptionDialog('CBL: Cosmic Odyssey (1988) (run 2)')

    await screen.findByTestId('queue-map-series-result')
    expect(mockedSearchSeries).toHaveBeenCalledWith('Cosmic Odyssey', 20, 0)
    expect(screen.getByTestId('queue-map-series-search-input')).toHaveValue('Cosmic Odyssey')
  })

  it('names the title difference when a volume genuinely mismatches', async () => {
    mockedPreview.mockResolvedValue(previewResponse([], { scope: {
      status: 'unavailable',
      scope_key: null,
      origin_issue_id: 1,
      series_label: 'An Unrelated Comic',
      basis: 'queue_thread_bootstrap_volume_identity_mismatch',
    } }))
    renderAdoptionDialog('CBL: Cosmic Odyssey (1988)')

    await userEvent.click(await screen.findByTestId('queue-map-series-result'))
    const explanation = await screen.findByText(/This ComicVine volume does not match this series/)
    expect(explanation).toHaveTextContent('The series is titled "CBL: Cosmic Odyssey (1988)"')
    expect(explanation).toHaveTextContent('the selected volume is "Saga"')
  })
})

import { cleanup, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { CblSourceDetailPanel } from '../components/CblSourceDetailPanel'
import { ToastProvider } from '../contexts/ToastProvider'
import type {
  CBLAdoptionPreview,
  CBLAdoptionPreviewEntry,
  CBLSourceEntryDetail,
  CBLSourceListDetail,
} from '../services/api-cbl-sources'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport

function entry(
  overrides: Partial<CBLSourceEntryDetail> & { position: number },
): CBLSourceEntryDetail {
  return {
    series_name: 'Ultimate Spider-Man',
    issue_number: String(overrides.position),
    volume_year: null,
    publication_year: null,
    comicvine_issue_id: `40000${overrides.position}`,
    comicvine_volume_id: '40501',
    ...overrides,
  }
}

function detailPage(entries: CBLSourceEntryDetail[]): CBLSourceListDetail {
  return {
    id: 7,
    name: 'Ultimate Reading Order',
    source_path: 'Marvel/Ultimate.cbl',
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel/Ultimate.cbl',
    declared_issue_count: entries.length,
    content_hash: 'hash-1',
    revision_sha: 'abcdef1234567890',
    entries_total: entries.length,
    entries_offset: 0,
    entries_limit: 200,
    entries,
  }
}

function previewEntry(
  overrides: Partial<CBLAdoptionPreviewEntry> & { cbl_position: number },
): CBLAdoptionPreviewEntry {
  return {
    cbl_entry_id: overrides.cbl_position,
    series_name: 'Ultimate Spider-Man',
    issue_number: String(overrides.cbl_position),
    series_group_id: `series-${overrides.cbl_position}`,
    adoption_class: 'missing_importable',
    adoption_decision: 'would_create_missing',
    adopted: true,
    comicvine_issue_id: `40000${overrides.cbl_position}`,
    comicvine_series_id: '40501',
    series_provider: 'comicvine',
    series_external_id: '40501',
    resolved_issue_id: null,
    canonical_issue_id: null,
    read_status: null,
    read_at: null,
    resolution_status: 'resolved',
    is_duplicate_identity: false,
    collection_excluded: false,
    collection_exclusion_ids: [],
    ...overrides,
  }
}

function ownedEntry(
  position: number,
  issueId: number,
  readStatus: 'read' | 'unread' = 'unread',
): CBLAdoptionPreviewEntry {
  return previewEntry({
    cbl_position: position,
    adoption_class: 'existing',
    adoption_decision: 'included_existing',
    resolved_issue_id: issueId,
    canonical_issue_id: issueId,
    read_status: readStatus,
  })
}

function previewWith(
  entries: CBLAdoptionPreviewEntry[],
  totalPositions = entries.length,
): CBLAdoptionPreview {
  return {
    source: {
      source_list_id: 7,
      source_repository: 'JoshCLWren/CBL-ReadingLists',
      source_path: 'Marvel/Ultimate.cbl',
      content_hash: 'hash-1',
      revision_sha: 'abcdef1234567890',
    },
    total_positions: totalPositions,
    entries,
    summary: {
      reused_existing_count: entries.filter((item) => item.adoption_class === 'existing').length,
      missing_would_create_count: entries.filter((item) => item.adoption_class !== 'existing').length,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: entries.length,
      final_adopted_order: entries.map((item) => item.cbl_position),
      reused_existing_positions: entries.flatMap((item) =>
        item.adoption_class === 'existing' ? [item.cbl_position] : [],
      ),
      missing_would_create_positions: entries.flatMap((item) =>
        item.adoption_class !== 'existing' ? [item.cbl_position] : [],
      ),
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
    },
  }
}

function installHandlers(detail: CBLSourceListDetail, preview: CBLAdoptionPreview): void {
  const handlers: HandlerMap = {
    'GET /api/v2/cblSources/7': () => ({ data: detail }),
    'GET /api/v2/cblSources/7/adoptionPreview': () => ({ data: preview }),
    'GET /api/v2/cblSources/7/readingListRelationships': () => ({
      data: {
        source_id: 7,
        source_revision_sha: 'abcdef1234567890',
        source_occurrence_count: detail.entries_total,
        relationships: [],
      },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-orders/': () => ({ data: { reading_orders: [] } }),
    'POST /api/v2/comicvine/issues:import': () => ({
      data: {
        thread_id: 9,
        issue_id: 77,
        external_identity_id: 1,
        reading_order_id: null,
        position: null,
        total_items: null,
      },
    }),
  }
  transport = installReadingListTransport(handlers)
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <ToastProvider>
        <MemoryRouter initialEntries={['/cbl-sources?list=7']}>
          <CblSourceDetailPanel listId={7} />
        </MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  installHandlers(
    detailPage([entry({ position: 1 }), entry({ position: 2 })]),
    previewWith([previewEntry({ cbl_position: 1 }), previewEntry({ cbl_position: 2 })]),
  )
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('CblSourceDetailPanel catalog context and progress', () => {
  it('shows real participation and reading progress derived from the preview', async () => {
    installHandlers(
      detailPage([entry({ position: 1 }), entry({ position: 2 })]),
      previewWith([
        ownedEntry(1, 42, 'unread'),
        ownedEntry(2, 43, 'read'),
        previewEntry({ cbl_position: 3 }),
      ], 3),
    )

    renderPanel()
    const progress = await screen.findByTestId('cbl-detail-progress')
    expect(progress).toHaveTextContent('2 of 3 positions already in ComicPile · 1 read')
  })

  it('omits participation progress when no source position is owned', async () => {
    renderPanel()

    await screen.findByTestId('cbl-source-detail')
    expect(screen.queryByTestId('cbl-detail-progress')).not.toBeInTheDocument()
  })

  it('shows the catalog-derived series span and issue years', async () => {
    installHandlers(
      detailPage([
        entry({ position: 1, publication_year: 2001 }),
        entry({ position: 2, series_name: 'Ultimate X-Men', volume_year: 2005 }),
      ]),
      previewWith([
        previewEntry({ cbl_position: 1, series_group_id: 'series-1', publication_year: 2001 }),
        previewEntry({ cbl_position: 2, series_group_id: 'series-2', volume_year: 2005 }),
      ]),
    )

    renderPanel()
    const detail = await screen.findByTestId('cbl-source-detail')
    await waitFor(() => expect(detail).toHaveTextContent('2 series · 2001–2005'))
    expect(screen.getByTestId('cbl-source-entry-1')).toHaveTextContent('2001')
    expect(screen.getByTestId('cbl-source-entry-2')).toHaveTextContent('2005')
  })
})

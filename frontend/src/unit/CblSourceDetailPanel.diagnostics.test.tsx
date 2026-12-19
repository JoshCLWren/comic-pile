import { cleanup, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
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
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let detailEntries: CBLSourceEntryDetail[]

function entry(overrides: Partial<CBLSourceEntryDetail> & { position: number }): CBLSourceEntryDetail {
  return {
    series_name: 'Ultimate Spider-Man',
    issue_number: String(overrides.position),
    volume_year: 2000,
    publication_year: 2000,
    comicvine_issue_id: '400001',
    comicvine_volume_id: '40501',
    ...overrides,
  }
}

function pageWithEntries(entries: CBLSourceEntryDetail[]): CBLSourceListDetail {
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

function previewEntry(overrides: Partial<CBLAdoptionPreviewEntry> & { cbl_position: number }): CBLAdoptionPreviewEntry {
  return {
    cbl_entry_id: overrides.cbl_position,
    series_name: 'Ultimate Spider-Man',
    issue_number: String(overrides.cbl_position),
    series_group_id: 'series-40501',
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
    collection_exclusion_reason: null,
    collection_exclusion_ids: [],
    ...overrides,
  }
}

function previewFor(entries: CBLAdoptionPreviewEntry[]): CBLAdoptionPreview {
  return {
    source: {
      source_list_id: 7,
      source_repository: 'JoshCLWren/CBL-ReadingLists',
      source_path: 'Marvel/Ultimate.cbl',
      content_hash: 'hash-1',
      revision_sha: 'abcdef1234567890',
    },
    total_positions: entries.length,
    entries,
    summary: {
      reused_existing_count: 0,
      missing_would_create_count: entries.length,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: entries.length,
      final_adopted_order: entries.map((item) => item.cbl_position),
      reused_existing_positions: [],
      missing_would_create_positions: entries.map((item) => item.cbl_position),
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
    },
  }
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

/** Text in the row outside nested disclosures. */
function defaultRowText(row: HTMLElement): string {
  // SAFETY: row is an HTMLElement from the rendered test list, so its deep clone is the same node type.
  const clone = row.cloneNode(true) as HTMLElement
  clone.querySelectorAll('details').forEach((details) => details.remove())
  return clone.textContent ?? ''
}

beforeEach(() => {
  detailEntries = [entry({ position: 1, comicvine_issue_id: '400002', comicvine_volume_id: '40501' })]
  const handlers: HandlerMap = {
    'GET /api/v2/cblSources/7': () => ({ data: pageWithEntries(detailEntries) }),
    'GET /api/v2/cblSources/7/adoptionPreview': () => ({
      data: previewFor([previewEntry({ cbl_position: 1 })]),
    }),
    'GET /api/v2/cblSources/7/readingListRelationships': () => ({
      data: {
        source_id: 7,
        source_revision_sha: 'abcdef1234567890',
        source_occurrence_count: detailEntries.length,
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
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('CblSourceDetailPanel Issue details diagnostics', () => {
  it('keeps raw issue and volume IDs out of the default row and inside collapsed Issue details', async () => {
    const user = userEvent.setup()
    renderPanel()

    const row = await screen.findByTestId('cbl-source-entry-1')
    expect(row).toHaveTextContent('1')
    expect(row).toHaveTextContent('Ultimate Spider-Man #1')
    expect(defaultRowText(row)).not.toContain('400002')
    expect(defaultRowText(row)).not.toContain('40501')
    expect(defaultRowText(row)).not.toContain('vol ')

    const summary = within(row).getByText('Issue details')
    const details = summary.closest('details')
    expect(details).not.toBeNull()
    expect(details).not.toHaveAttribute('open')
    expect(summary.closest('summary')).not.toHaveTextContent('400002')
    expect(summary.closest('summary')).not.toHaveTextContent('40501')
    expect(details).toHaveTextContent('ComicVine issue 400002')
    expect(details).toHaveTextContent('vol 40501')

    await user.click(summary)
    expect(details).toHaveAttribute('open')
  })

  it('omits the volume line when the entry has no ComicVine volume ID', async () => {
    detailEntries = [entry({ position: 1, comicvine_issue_id: '400003', comicvine_volume_id: null })]
    renderPanel()

    const row = await screen.findByTestId('cbl-source-entry-1')
    expect(defaultRowText(row)).not.toContain('400003')
    expect(defaultRowText(row)).not.toContain('vol ')

    const details = within(row).getByText('Issue details').closest('details')
    expect(details).not.toBeNull()
    expect(details).not.toHaveAttribute('open')
    expect(details).toHaveTextContent('ComicVine issue 400003')
    expect(details).not.toHaveTextContent('vol ')
  })

  it('keeps the exact ComicVine IDs in the source-only import payload', async () => {
    const user = userEvent.setup()
    detailEntries = [entry({ position: 2, series_name: 'Ultimate Spider-Man', issue_number: '2', comicvine_issue_id: '400002', comicvine_volume_id: '40501' })]
    renderPanel()

    const row = await screen.findByTestId('cbl-source-entry-2')
    await waitFor(() => expect(within(row).getByRole('button', { name: 'Add to ComicPile' })).toBeInTheDocument())
    await user.click(within(row).getByRole('button', { name: 'Add to ComicPile' }))

    const dialog = await screen.findByTestId('add-to-comicpile-dialog')
    await user.click(within(dialog).getByRole('button', { name: 'Add to ComicPile' }))
    await waitFor(() => expect(transport.calls('POST /api/v2/comicvine/issues:import')).toHaveLength(1))

    expect(
      jsonBody<{ comicvine_issue_id: number; comicvine_volume_id: number | null }>(
        transport.calls('POST /api/v2/comicvine/issues:import')[0]!,
      ),
    ).toMatchObject({
      comicvine_issue_id: 400002,
      comicvine_volume_id: 40501,
    })
  })
})

import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { CblSourceDetailPanel } from '../components/CblSourceDetailPanel'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import { issueCardsApi } from '../services/issueCardsApi'
import type {
  CBLAdoptionClass,
  CBLAdoptionPreview,
  CBLAdoptionPreviewEntry,
  CBLSourceEntryDetail,
  CBLSourceListDetail,
} from '../services/api-cbl-sources'

const mocks = vi.hoisted(() => ({
  detail: vi.fn(),
  preview: vi.fn(),
  listReadingOrders: vi.fn(),
}))

vi.mock('../services/api-cbl-sources', () => ({
  cblSourcesApi: {
    detail: mocks.detail,
    preview: mocks.preview,
  },
}))

vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: { list: mocks.listReadingOrders },
}))

const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
const toast = createToastSpy()

const PAGE_SIZE = 200
const TOTAL_POSITIONS = 2210

function entryAt(position: number): CBLSourceEntryDetail {
  return {
    position,
    series_name: 'Ultimate Spider-Man',
    issue_number: String(position),
    volume_year: 2000,
    publication_year: 2000,
    comicvine_issue_id: `4000-${position}`,
    comicvine_volume_id: '4000-vol-1',
  }
}

function pageAt(offset: number): CBLSourceListDetail {
  const count = Math.min(PAGE_SIZE, TOTAL_POSITIONS - offset)
  return {
    id: 7,
    name: 'Ultimate Reading Order',
    source_path: 'Marvel/Ultimate.cbl',
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel/Ultimate.cbl',
    declared_issue_count: TOTAL_POSITIONS,
    content_hash: 'hash-1',
    revision_sha: 'abcdef1234567890',
    entries_total: TOTAL_POSITIONS,
    entries_offset: offset,
    entries_limit: PAGE_SIZE,
    entries: Array.from({ length: count }, (_, index) => entryAt(offset + index + 1)),
  }
}

/** One short source page holding exactly the supplied occurrences. */
function pageWithEntries(entries: CBLSourceEntryDetail[]): CBLSourceListDetail {
  return { ...pageAt(0), entries_total: entries.length, entries }
}

/** One adoption-preview occurrence at an exact source position. */
function previewEntry(
  position: number,
  adoptionClass: CBLAdoptionClass,
  resolvedIssueId: number | null,
  comicvineIssueId: string | null = `40000${position}`,
): CBLAdoptionPreviewEntry {
  const owned = adoptionClass === 'existing'
  return {
    cbl_position: position,
    cbl_entry_id: position,
    series_name: 'Ultimate Spider-Man',
    issue_number: String(position),
    series_group_id: 'series-40501',
    adoption_class: adoptionClass,
    adoption_decision: owned ? 'included_existing' : 'would_create_missing',
    adopted: adoptionClass !== 'ambiguous_unresolved',
    comicvine_issue_id: comicvineIssueId,
    comicvine_series_id: comicvineIssueId == null ? null : '40501',
    series_provider: comicvineIssueId == null ? null : 'comicvine',
    series_external_id: comicvineIssueId == null ? null : '40501',
    resolved_issue_id: resolvedIssueId,
    canonical_issue_id: resolvedIssueId,
    read_status: owned ? 'unread' : null,
    read_at: null,
    resolution_status: 'resolved',
    is_duplicate_identity: false,
  }
}

/** The read-only adoption preview covering exactly the supplied occurrences. */
function previewFor(entries: CBLAdoptionPreviewEntry[]): CBLAdoptionPreview {
  const owned = entries.filter((entry) => entry.adoption_class === 'existing')
  const notOwned = entries.filter((entry) => entry.adoption_class !== 'existing')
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
      reused_existing_count: owned.length,
      missing_would_create_count: notOwned.length,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: entries.length,
      final_adopted_order: entries.map((entry) => entry.cbl_position),
      reused_existing_positions: owned.map((entry) => entry.cbl_position),
      missing_would_create_positions: notOwned.map((entry) => entry.cbl_position),
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
    },
  }
}

function renderPanel(state?: unknown) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const initialEntry = state
    ? { pathname: '/cbl-sources', search: '?list=7', state }
    : '/cbl-sources?list=7'
  return render(
    <QueryClientProvider client={client}>
      <ToastContextSpy value={toast}>
        <MemoryRouter initialEntries={[initialEntry]}>
          <CblSourceDetailPanel listId={7} />
        </MemoryRouter>
      </ToastContextSpy>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  vi.resetAllMocks()
  // Every test resolves the same bounded card batch and reading-order lookup;
  // the ownership preview defaults to "nothing resolves yet".
  fetchCards.mockResolvedValue([])
  mocks.listReadingOrders.mockResolvedValue({ reading_orders: [] })
  mocks.preview.mockResolvedValue(previewFor([]))
})

describe('CblSourceDetailPanel', () => {
  it('pages beyond 2,000 positions with bounded 200-position requests', async () => {
    mocks.detail.mockImplementation(
      (_listId: number, params: { offset: number; limit: number }) =>
        Promise.resolve(pageAt(params.offset)),
    )

    renderPanel()
    await screen.findByTestId('cbl-source-detail')

    expect(mocks.detail).toHaveBeenCalledTimes(1)
    expect(mocks.detail).toHaveBeenNthCalledWith(1, 7, { offset: 0, limit: PAGE_SIZE })
    expect(screen.getByRole('button', { name: /Show more positions/ })).toHaveTextContent(
      `200 of ${TOTAL_POSITIONS}`,
    )

    // Eleven pages of at most 200 positions each crosses the 2,000-position
    // boundary without ever asking the API for an unbounded page.
    // Query the pager button by structure and compare its text directly:
    // role/text queries rescan every rendered row on each DOM mutation, which
    // dominates the runtime of this list-growth loop under CPU contention.
    const pager = () => {
      const button = screen.getByTestId('cbl-source-detail').querySelector(':scope > button')
      if (!button) throw new Error('Show more positions button is not rendered')
      return button
    }
    for (let offset = PAGE_SIZE; offset <= 2000; offset += PAGE_SIZE) {
      fireEvent.click(pager())
      // Wait for the rendered result of this page, not just the request: the
      // button is disabled while the next page is in flight, so clicking again
      // before it re-renders would be a no-op.
      const loaded = Math.min(offset + PAGE_SIZE, TOTAL_POSITIONS)
      await waitFor(
        () => expect(pager().textContent).toContain(`${loaded} of ${TOTAL_POSITIONS}`),
        { timeout: 10_000 },
      )
      expect(mocks.detail).toHaveBeenLastCalledWith(7, { offset, limit: PAGE_SIZE })
    }

    expect(mocks.detail).toHaveBeenCalledTimes(11)
    expect(
      mocks.detail.mock.calls.every(([, params]) => params.limit === PAGE_SIZE),
    ).toBe(true)
    expect(screen.getByRole('button', { name: /Show more positions/ })).toHaveTextContent(
      `2200 of ${TOTAL_POSITIONS}`,
    )
  })

  it('keeps the raw path and revision inside collapsed Source details (#4171)', async () => {
    const user = userEvent.setup()
    mocks.detail.mockResolvedValue(pageAt(0))
    renderPanel()

    const detail = await screen.findByTestId('cbl-source-detail')
    // Reader-friendly identity and stable counts stay in the default view.
    expect(detail).toHaveTextContent('Ultimate Reading Order')
    expect(detail).toHaveTextContent('JoshCLWren/CBL-ReadingLists')
    expect(detail).toHaveTextContent('2210 positions')

    const disclosure = screen.getByText('Source details').closest('details')
    expect(disclosure).not.toBeNull()
    expect(disclosure).not.toHaveAttribute('open')
    // The path and revision are present, but only inside the closed disclosure.
    expect(disclosure).toContainElement(screen.getByText('Marvel/Ultimate.cbl'))
    expect(disclosure).toContainElement(screen.getByText('Revision abcdef12'))
    for (const text of ['Marvel/Ultimate.cbl', 'Revision abcdef12']) {
      expect(
        screen.queryAllByText(text).filter((node) => !disclosure?.contains(node)),
      ).toHaveLength(0)
    }

    await user.click(screen.getByText('Source details'))
    expect(disclosure).toHaveAttribute('open')
  })

  it('returns to the surface recorded in router state', async () => {
    mocks.detail.mockResolvedValue(pageAt(0))
    renderPanel({ from: '/thread/3', label: 'Series' })

    const back = await screen.findByRole('link', { name: 'Back to Series' })
    expect(back).toHaveAttribute('href', '/thread/3')
  })

  it('retries after a failed source load', async () => {
    const user = userEvent.setup()
    mocks.detail
      .mockRejectedValueOnce(new Error('source unavailable'))
      .mockResolvedValueOnce(pageAt(0))
    renderPanel()

    expect(await screen.findByRole('alert')).toHaveTextContent('Unable to load this CBL source.')
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    expect(await screen.findByTestId('cbl-source-detail')).toHaveTextContent(
      'Ultimate Reading Order',
    )
  })

  it('omits optional provenance and hides paging for a complete short source', async () => {
    mocks.detail.mockResolvedValue({
      ...pageAt(0),
      name: '',
      source_path: '',
      source_repository: '',
      revision_sha: '',
      entries_total: 1,
      entries: [
        {
          position: 1,
          series_name: 'Minimal Series',
          issue_number: '1',
          volume_year: null,
          publication_year: null,
          comicvine_issue_id: '4000-minimal',
          comicvine_volume_id: null,
        },
      ],
    })
    renderPanel()

    const detail = await screen.findByTestId('cbl-source-detail')
    expect(detail.querySelector('h2')).toHaveTextContent('CBL source')
    expect(detail).toHaveTextContent('Shared CBL source')
    expect(detail).not.toHaveTextContent('revision')
    expect(detail).not.toHaveTextContent('vol ')
    expect(detail).not.toHaveTextContent('Show more positions')
  })

  it('falls back to Reading Plans when router state is absent', async () => {
    mocks.detail.mockResolvedValue(pageAt(0))
    renderPanel()

    const back = await screen.findByRole('link', { name: 'Back to Reading Plans' })
    expect(back).toHaveAttribute('href', '/continuity-plans')
  })

  it('renders the shared card only for a canonically owned position and an add flow for a source-only row', async () => {
    const user = userEvent.setup()
    mocks.detail.mockResolvedValue(pageWithEntries([entryAt(1), entryAt(2)]))
    mocks.preview.mockResolvedValue(
      previewFor([previewEntry(1, 'existing', 4242), previewEntry(2, 'missing_importable', null)]),
    )
    renderPanel()

    await screen.findByTestId('cbl-source-detail')

    // The owned position mounts exactly one treatment: the shared covered card.
    expect(await screen.findByTestId('cbl-source-owned-1')).toBeInTheDocument()
    expect(screen.getByTestId('issue-card-trigger-4242')).toBeInTheDocument()
    const ownedRow = screen.getByTestId('cbl-source-entry-1')
    expect(within(ownedRow).queryByTestId('comic-mapping-action')).not.toBeInTheDocument()
    // Only the canonical id enters the bounded card batch.
    expect(fetchCards).toHaveBeenCalledWith([4242])

    // The source-only position never fabricates an owned card: it gets the
    // independent provider-only Add to ComicPile flow instead.
    const sourceRow = screen.getByTestId('cbl-source-entry-2')
    expect(within(sourceRow).queryByTestId('cbl-source-owned-2')).not.toBeInTheDocument()
    const addAction = within(sourceRow).getByTestId('comic-mapping-action')
    expect(addAction).toHaveAttribute('data-mapping-scope', 'provider-only')

    await user.click(within(sourceRow).getByRole('button', { name: 'Add to ComicPile' }))
    const dialog = await screen.findByTestId('add-to-comicpile-dialog')
    expect(dialog).toHaveTextContent('Ultimate Spider-Man #2')
  })

  it('never mounts a shared card or a card request for a placeholder resolved id', async () => {
    mocks.detail.mockResolvedValue(pageWithEntries([entryAt(1)]))
    mocks.preview.mockResolvedValue(previewFor([previewEntry(1, 'existing', 0)]))
    renderPanel()

    await screen.findByTestId('cbl-source-detail')

    expect(screen.queryByTestId('cbl-source-owned-1')).not.toBeInTheDocument()
    expect(screen.queryByTestId('issue-card-trigger-0')).not.toBeInTheDocument()
    expect(fetchCards).not.toHaveBeenCalled()
    // The row is still actionable through the independent provider-only flow.
    expect(
      within(screen.getByTestId('cbl-source-entry-1')).getByTestId('comic-mapping-action'),
    ).toHaveAttribute('data-mapping-scope', 'provider-only')
  })

  it('leaves a row with no Comic Vine identity as a plain reference', async () => {
    mocks.detail.mockResolvedValue(pageWithEntries([{ ...entryAt(1), comicvine_issue_id: null }]))
    mocks.preview.mockResolvedValue(
      previewFor([previewEntry(1, 'missing_importable', null, null)]),
    )
    renderPanel()

    await screen.findByTestId('cbl-source-detail')

    const row = screen.getByTestId('cbl-source-entry-1')
    expect(within(row).queryByTestId('cbl-source-owned-1')).not.toBeInTheDocument()
    expect(within(row).queryByTestId('comic-mapping-action')).not.toBeInTheDocument()
    expect(fetchCards).not.toHaveBeenCalled()
  })

  it('keeps every entry as a plain reference when the ownership preview fails', async () => {
    mocks.detail.mockResolvedValue(pageWithEntries([entryAt(1)]))
    mocks.preview.mockRejectedValueOnce(new Error('preview unavailable'))
    renderPanel()

    const notice = await screen.findByTestId('cbl-source-actions-unavailable')
    expect(notice).toHaveTextContent('references only')
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument()
    expect(screen.queryByTestId('cbl-source-owned-1')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Add to ComicPile' })).not.toBeInTheDocument()
    expect(fetchCards).not.toHaveBeenCalled()
  })
})

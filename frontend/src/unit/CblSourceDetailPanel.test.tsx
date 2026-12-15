import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { CblSourceDetailPanel } from '../components/CblSourceDetailPanel'
import { cblSourcesApi } from '../services/api-cbl-sources'
import { cast } from '../utils/cast'
import { issueCardsApi } from '../services/issueCardsApi'
import type {
  CBLAdoptionPreview,
  CBLAdoptionPreviewEntry,
  CBLSourceEntryDetail,
  CBLSourceListDetail,
} from '../services/api-cbl-sources'

const mocks = vi.hoisted(() => ({
  detail: vi.fn(),
  preview: vi.fn(),
  readingListRelationships: vi.fn(),
}))

vi.mock('../services/api-cbl-sources', () => ({
  cblSourcesApi: {
    detail: mocks.detail,
    preview: mocks.preview,
  },
}))

// The factory above predates the relationships read; attach its spy here so
// the shared mock shape stays untouched.
cast<{ readingListRelationships: typeof mocks.readingListRelationships }>(
  cblSourcesApi,
).readingListRelationships = mocks.readingListRelationships

const dialogProps = vi.hoisted(() => ({
  // SAFETY: vi.hoisted initializes this mutable slot to null before the module
  // mocks run, so null is the intentional empty state; the annotation only
  // describes the props the mocked dialog assigns before a test reads them.
  current: null as null | {
    isOpen: boolean
    seriesName: string | null
    volumeYear?: number | null
    issueNumber: string | null
    comicvineIssueId: string
    comicvineVolumeId?: string | number | null
    onAdded: (threadId: number) => void
  },
}))

vi.mock('../components/AddToComicPileDialog', () => ({
  default: (props: {
    isOpen: boolean
    seriesName: string | null
    volumeYear?: number | null
    issueNumber: string | null
    comicvineIssueId: string
    comicvineVolumeId?: string | number | null
    onAdded: (threadId: number) => void
  }) => {
    dialogProps.current = props
    if (!props.isOpen) return null
    return (
      <div
        data-testid="add-to-comicpile-dialog"
        data-series={props.seriesName ?? ''}
        data-volume-year={props.volumeYear ?? ''}
        data-issue={props.issueNumber ?? ''}
        data-cv={props.comicvineIssueId}
        data-cv-volume={props.comicvineVolumeId ?? ''}
      >
        <button type="button" data-testid="confirm-add" onClick={() => props.onAdded(9)}>
          Confirm add
        </button>
      </div>
    )
  },
}))

const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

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

/** One page of exact occurrences addressed by their own numeric Comic Vine ids. */
function pageWithEntries(entries: CBLSourceEntryDetail[]): CBLSourceListDetail {
  return { ...pageAt(0), entries_total: entries.length, entries }
}

/** Two exact occurrences: position 1 resolves to an owned Issue, position 2 does not. */
function twoEntryPage(): CBLSourceListDetail {
  return pageWithEntries([
    {
      position: 1,
      series_name: 'Ultimate Spider-Man',
      issue_number: '1',
      volume_year: 2000,
      publication_year: 2000,
      comicvine_issue_id: '400001',
      comicvine_volume_id: '40501',
    },
    {
      position: 2,
      series_name: 'Ultimate Spider-Man',
      issue_number: '2',
      volume_year: 2000,
      publication_year: 2000,
      comicvine_issue_id: '400002',
      comicvine_volume_id: '40501',
    },
  ])
}

function previewEntry(
  overrides: Partial<CBLAdoptionPreviewEntry> & { cbl_position: number },
): CBLAdoptionPreviewEntry {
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
    ...overrides,
  }
}

function previewFor(
  entries: CBLAdoptionPreviewEntry[],
  totalPositions = entries.length,
): CBLAdoptionPreview {
  const owned = entries.filter((entry) => entry.adoption_class === 'existing')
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
      reused_existing_count: owned.length,
      missing_would_create_count: entries.length - owned.length,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: entries.length,
      final_adopted_order: entries.map((entry) => entry.cbl_position),
      reused_existing_positions: owned.map((entry) => entry.cbl_position),
      missing_would_create_positions: entries.flatMap((entry) =>
        entry.adoption_class === 'existing' ? [] : [entry.cbl_position],
      ),
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
    },
  }
}

function ownedPosition(position: number, issueId: number): CBLAdoptionPreviewEntry {
  return previewEntry({
    cbl_position: position,
    adoption_class: 'existing',
    adoption_decision: 'included_existing',
    resolved_issue_id: issueId,
    canonical_issue_id: issueId,
    read_status: 'unread',
  })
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
      <MemoryRouter initialEntries={[initialEntry]}>
        <CblSourceDetailPanel listId={7} />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  vi.resetAllMocks()
  fetchCards.mockResolvedValue([])
  // Ownership evidence is read-only; without it every row stays a reference.
  mocks.preview.mockResolvedValue(previewFor([]))
  mocks.readingListRelationships.mockResolvedValue({
    source_id: 7,
    source_revision_sha: 'abcdef1234567890',
    source_occurrence_count: 2,
    relationships: [],
  })
  dialogProps.current = null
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

  it('falls back to CBL sources when router state is absent', async () => {
    mocks.detail.mockResolvedValue(pageAt(0))
    renderPanel()

    const back = await screen.findByRole('link', { name: 'Back to CBL sources' })
    expect(back).toHaveAttribute('href', '/cbl-sources')
  })

  it('renders the shared covered card only for the position the preview resolves as owned (#5905)', async () => {
    mocks.detail.mockResolvedValue(twoEntryPage())
    mocks.preview.mockResolvedValue(
      previewFor([ownedPosition(1, 42), previewEntry({ cbl_position: 2 })]),
    )
    fetchCards.mockResolvedValue([
      {
        issue_id: 42,
        thread_id: 3,
        thread_title: 'Ultimate Spider-Man',
        issue_number: '1',
        status: 'unread',
        rating: null,
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        comicvine_issue_id: '400001',
        cover_image_url: 'https://comicvine.gamespot.com/a/ultimate-spider-man-1.jpg',
      },
    ])

    renderPanel()
    const ownedRow = await screen.findByTestId('cbl-source-entry-1')
    const sourceRow = await screen.findByTestId('cbl-source-entry-2')

    await waitFor(() => expect(fetchCards).toHaveBeenCalledWith([42]))
    expect(within(ownedRow).getByTestId('issue-card-trigger-42')).toBeInTheDocument()
    expect(
      within(ownedRow).queryByRole('button', { name: 'Add to ComicPile' }),
    ).not.toBeInTheDocument()

    // The source-only occurrence keeps its identity text and gets exactly one
    // provider-only add affordance — never a fabricated owned card.
    expect(sourceRow).toHaveTextContent('400002')
    expect(within(sourceRow).queryByTestId(/^issue-card-trigger/)).not.toBeInTheDocument()
    expect(within(sourceRow).getByTestId('comic-mapping-action')).toHaveAttribute(
      'data-mapping-scope', 'provider-only',
    )
    expect(screen.getAllByTestId('comic-mapping-action')).toHaveLength(1)
  })

  it('opens the reused Add to ComicPile flow for a source-only occurrence (#5905)', async () => {
    const user = userEvent.setup()
    mocks.detail.mockResolvedValue(twoEntryPage())
    mocks.preview.mockResolvedValue(
      previewFor([ownedPosition(1, 42), previewEntry({ cbl_position: 2 })]),
    )

    renderPanel()
    const sourceRow = await screen.findByTestId('cbl-source-entry-2')
    await user.click(within(sourceRow).getByRole('button', { name: 'Add to ComicPile' }))

    const dialog = await screen.findByTestId('add-to-comicpile-dialog')
    expect(dialog).toHaveAttribute('data-series', 'Ultimate Spider-Man')
    expect(dialog).toHaveAttribute('data-volume-year', '2000')
    expect(dialog).toHaveAttribute('data-issue', '2')
    expect(dialog).toHaveAttribute('data-cv', '400002')
    expect(dialog).toHaveAttribute('data-cv-volume', '40501')
  })

  it('keeps every entry a plain reference while ownership evidence is unavailable (#5905)', async () => {
    mocks.detail.mockResolvedValue(twoEntryPage())
    mocks.preview.mockRejectedValue(new Error('preview unavailable'))

    renderPanel()
    expect(await screen.findByTestId('cbl-source-actions-unavailable')).toHaveTextContent(
      'Issue actions are unavailable for this source right now',
    )
    expect(screen.queryAllByTestId('comic-mapping-action')).toHaveLength(0)
    expect(screen.queryByTestId(/^issue-card-trigger/)).not.toBeInTheDocument()
    expect(screen.getByTestId('cbl-source-entry-1')).toHaveTextContent('400001')
  })

  it('swaps a source-only add affordance for the shared card after import (#5905)', async () => {
    const user = userEvent.setup()
    mocks.detail.mockResolvedValue(
      pageWithEntries([
        {
          position: 2,
          series_name: 'Ultimate Spider-Man',
          issue_number: '2',
          volume_year: 2000,
          publication_year: 2000,
          comicvine_issue_id: '400002',
          comicvine_volume_id: '40501',
        },
      ]),
    )
    mocks.preview
      .mockResolvedValueOnce(previewFor([previewEntry({ cbl_position: 2 })]))
      .mockResolvedValue(previewFor([ownedPosition(2, 77)]))
    fetchCards.mockResolvedValue([
      {
        issue_id: 77,
        thread_id: 9,
        thread_title: 'Ultimate Spider-Man',
        issue_number: '2',
        status: 'unread',
        rating: null,
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        comicvine_issue_id: '400002',
        cover_image_url: null,
      },
    ])

    renderPanel()
    const sourceRow = await screen.findByTestId('cbl-source-entry-2')
    await user.click(within(sourceRow).getByRole('button', { name: 'Add to ComicPile' }))
    await user.click(within(await screen.findByTestId('add-to-comicpile-dialog')).getByTestId('confirm-add'))

    // The refreshed preview now resolves this position, so the row renders the
    // shared card from the same bounded batch instead of offering Add again.
    expect(await screen.findByTestId('issue-card-trigger-77')).toBeInTheDocument()
    await waitFor(() => expect(fetchCards).toHaveBeenCalledWith([77]))
    expect(screen.queryAllByTestId('comic-mapping-action')).toHaveLength(0)
    expect(screen.queryByTestId('add-to-comicpile-dialog')).not.toBeInTheDocument()
  })
})

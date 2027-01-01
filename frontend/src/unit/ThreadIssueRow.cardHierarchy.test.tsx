import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { MemoryRouter } from 'react-router-dom'
import { ThreadIssueRow } from '../pages/ThreadDetailView/ThreadIssueRow'
import api from '../services/api'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import type { EffectiveTagsResponse, Tag } from '../services/api-tags'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

type RowProps = Parameters<typeof ThreadIssueRow>[0]
type RowIssue = RowProps['issues'][number]

// The real mapping action renders when the action card expands. Card reads
// stay on the service spy below; the ledger answers the expanded card's
// identity read and proves nothing else reaches the network.
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

const intelligence: ComicVineIssueIntelligence = {
  comicvine_issue_id: '8278-162',
  comicvine_url: 'https://comicvine.gamespot.com/daredevil-162/8278-162/',
  series_name: 'Daredevil',
  series_id: 82,
  issue_number: '162',
  name: null,
  description: null,
  image_url: null,
  cover_date: null,
  store_date: null,
  creators: [],
  story_arcs: [],
  metadata_status: 'hydrated',
  refresh_retry_after_seconds: null,
}

const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

// A Daredevil #162-like credit block: many creators with roles, the exact
// shape that used to squeeze the issue number between buttons.
const longCredits = [
  { name: 'Mark Waid', roles: ['Writer'] },
  { name: 'Frank Miller', roles: ['Penciller'] },
  { name: 'David Mazzucchelli', roles: ['Penciller'] },
  { name: 'Joe Quesada', roles: ['Penciller'] },
  { name: 'Dennis Janzer', roles: ['Penciller'] },
  { name: 'Kim DeMulder', roles: ['Inker'] },
  { name: 'Greg Wright', roles: ['Inker'] },
  { name: 'Richard Starkings', roles: ['Letterer'] },
]

function tag(id: number, name: string): Tag {
  return {
    id, name, normalized_name: name.toLowerCase(), scope: 'private' as const,
    owner_user_id: 1, color: '#DC2626', created_at: '', updated_at: '',
  }
}

const bornAgain = tag(1, 'Born again')
const kingpin = tag(2, 'Kingpin')

const rowTags: EffectiveTagsResponse = {
  target_type: 'Issue',
  target_id: 162,
  direct_tags: [bornAgain],
  effective_tags: [
    { tag: bornAgain, direct: true, sources: [{ target_type: 'Issue', target_id: 162, display_name: '#162' }] },
    { tag: kingpin, direct: false, sources: [{ target_type: 'Thread', target_id: 55, display_name: 'Daredevil' }] },
  ],
}

function cardFor(status: 'read' | 'unread', rating: number | null): IssueCard {
  return {
    issue_id: 162, thread_id: 55, thread_title: 'Daredevil', issue_number: '162',
    status, rating, read_at: status === 'read' ? '2026-01-01T00:00:00Z' : null,
    mapping_state: 'confirmed', has_confirmed_identity: true,
    comicvine_issue_id: '8278-162',
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/original/daredevil-162.jpg',
  }
}

const compactCover = 'https://comicvine.gamespot.com/a/uploads/scale_small/daredevil-162.jpg'

// SAFETY: the stub supplies only the fields this presentation row reads;
// the server contract remains the authority for the full Issue shape.
const unreadIssue = {
  id: 162, thread_id: 55, issue_number: '162', status: 'unread',
  read_at: null, created_at: '2026-01-01T00:00:00Z',
} as RowIssue
// SAFETY: the stub supplies only the fields this presentation row reads;
// the server contract remains the authority for the full Issue shape.
const readIssue = {
  id: 162, thread_id: 55, issue_number: '162', status: 'read',
  read_at: '2026-01-01T00:00:00Z', created_at: '2026-01-01T00:00:00Z',
} as RowIssue

function baseProps(overrides: Partial<RowProps> = {}): RowProps {
  // SAFETY: the stubs supply only the fields this presentation row reads;
  // the server contract remains the authority for the full shapes.
  return {
    issue: unreadIssue,
    // The row reads the single `issue`, never the panel-wide list.
    issues: [],
    rowTags,
    thread: { id: 55, title: 'Daredevil' } as RowProps['thread'],
    deepLinkedIssueId: null,
    setDeepLinkedIssueId: vi.fn(),
    bulkSelectMode: false,
    selectedIssueIds: new Set<number>(),
    handleToggleIssueSelection: vi.fn(),
    issueCreatorsByIssueId: new Map([[162, longCredits]]),
    seriesCreatorCredits: [],
    setTagEditorIssue: vi.fn(),
    cardsByIssue: new Map([[162, cardFor('unread', null)]]),
    issuesQuery: { refetch: vi.fn() } as never,
    ...overrides,
  } as RowProps
}

function renderRow(props: Partial<RowProps> = {}) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter initialEntries={['/thread/55']}>
        <ThreadIssueRow {...baseProps(props)} />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

function rowElement() {
  return screen.getByRole('group', { name: 'Issue #162 in Daredevil' })
}

function detailsToggle() {
  return within(rowElement()).getByRole('button', { name: 'Show details for issue #162' })
}

beforeEach(() => {
  ledger = installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/issues/162/comicvine': () => ({ data: intelligence }),
    },
  })
  fetchCards.mockReset()
  fetchCards.mockResolvedValue([])
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

describe('series issue card hierarchy (#8278)', () => {
  it('leads the collapsed card with one cover, the full identity, and one concise status', () => {
    renderRow()
    const row = rowElement()

    // The shared covered trigger owns the identity: cover, full title and
    // issue number, and the concise reading state beside the action entry.
    const trigger = within(row).getByRole('button', {
      name: 'Reading and ComicVine match actions for Daredevil #162',
    })
    expect(trigger).toHaveAttribute('aria-expanded', 'false')
    expect(within(row).getByText('Daredevil #162')).toBeInTheDocument()
    expect(trigger).toHaveTextContent('Unread · Read / Rate / Match')
    expect(within(row).getAllByRole('img', { name: 'Cover for Daredevil #162' })).toHaveLength(1)
    expect(within(row).getByRole('img', { name: 'Cover for Daredevil #162' })).toHaveAttribute('src', compactCover)

    // No duplicate identity: the old standalone number span is gone, and the
    // full identity appears exactly once.
    expect(within(row).queryByText('#162')).not.toBeInTheDocument()
    expect(within(row).getAllByText('Daredevil #162')).toHaveLength(1)

    // No duplicate status: the old uppercase Read/Unread span is gone. The
    // trigger's combined state line is the only status carrier.
    expect(within(row).queryByText('Read', { exact: true })).not.toBeInTheDocument()
    expect(within(row).queryByText('Unread', { exact: true })).not.toBeInTheDocument()

    // Detailed metadata stays out of the collapsed card: no credit squeeze,
    // no tag row, and the disclosure region is not even mounted.
    expect(within(row).queryByText(/Mark Waid/)).not.toBeInTheDocument()
    expect(within(row).queryByText('Kingpin')).not.toBeInTheDocument()
    expect(screen.queryByTestId('issue-details-162')).not.toBeInTheDocument()
    expect(detailsToggle()).toHaveAttribute('aria-expanded', 'false')
    // A collapsed row must not dangle an aria-controls IDREF (#8166).
    expect(detailsToggle()).not.toHaveAttribute('aria-controls')
    expect(fetchCards).not.toHaveBeenCalled()
  })

  it('keeps read+rated state concise and discloses full credits, tag provenance, and secondary actions on demand', async () => {
    const user = userEvent.setup()
    renderRow({
      cardsByIssue: new Map([[162, cardFor('read', 4.5)]]),
      issue: readIssue,
    })
    const row = rowElement()
    const trigger = within(row).getByRole('button', {
      name: 'Reading and ComicVine match actions for Daredevil #162',
    })
    expect(trigger).toHaveTextContent('Read · Rated 4.5 · Read / Rate / Match')
    expect(within(row).queryByText('Read', { exact: true })).not.toBeInTheDocument()

    await user.click(detailsToggle())
    const details = screen.getByTestId('issue-details-162')
    const toggle = within(row).getByRole('button', { name: 'Hide details for issue #162' })
    expect(toggle).toHaveAttribute('aria-expanded', 'true')
    expect(toggle).toHaveAttribute('aria-controls', details.id)

    // Full credits arrive whole, never truncated or squeezed.
    for (const creator of longCredits) {
      expect(details).toHaveTextContent(`${creator.name} (${creator.roles[0]})`)
    }

    // Direct tags stay solid; inherited tags keep their read-only provenance
    // affordance, which opens the source link on a second disclosure.
    expect(within(details).getByText('Born again').closest('span[class*="rounded-full"]')).not.toHaveClass('border-dashed')
    const inherited = within(details).getByText('Kingpin').closest('span[class*="rounded-full"]')
    expect(inherited).toHaveClass('border-dashed')
    expect(within(details).getByText('Inherited')).toBeInTheDocument()
    await user.click(within(details).getByRole('button', { name: 'Show sources for inherited tag Kingpin' }))
    expect(await within(details).findByRole('link', { name: /Series: Daredevil/ })).toBeInTheDocument()

    // Secondary actions keep accessible labels: canonical tag editing and
    // shared reading-list discovery.
    expect(within(details).getByRole('button', { name: 'Edit tags for issue #162' })).toHaveClass('min-h-11', 'sm:min-h-9')
    expect(within(details).getByTestId('cbl-comic-162-open')).toHaveTextContent('Find shared reading lists')

    // Closing the disclosure unmounts the region and drops the IDREF.
    await user.click(toggle)
    expect(screen.queryByTestId('issue-details-162')).not.toBeInTheDocument()
    expect(within(row).getByRole('button', { name: 'Show details for issue #162' })).not.toHaveAttribute('aria-controls')
  })

  it('routes the disclosed tag button into the canonical issue tag editor', async () => {
    const user = userEvent.setup()
    const setTagEditorIssue = vi.fn()
    renderRow({ setTagEditorIssue })
    await user.click(detailsToggle())
    await user.click(within(screen.getByTestId('issue-details-162')).getByRole('button', { name: 'Edit tags for issue #162' }))
    expect(setTagEditorIssue).toHaveBeenCalledExactlyOnceWith({ id: 162, issue_number: '162' })
  })

  it('keeps the canonical Read/Rate/Match action surface one activation away without a per-row batch read', async () => {
    const user = userEvent.setup()
    renderRow()
    const row = rowElement()
    await user.click(within(row).getByRole('button', {
      name: 'Reading and ComicVine match actions for Daredevil #162',
    }))
    const card = screen.getByTestId('comic-issue-card')
    expect(card).toHaveAttribute('aria-label', 'Issue Daredevil #162')
    expect(within(card).getByRole('button', { name: 'Read now' })).toBeEnabled()
    expect(within(card).getByRole('button', { name: 'Rate / Mark read' })).toBeEnabled()
    // The shared mapping control remains part of the same canonical card.
    expect(within(card).getByTestId('comic-mapping-action')).toBeInTheDocument()
    // The owning batch already resolved this card: no second card request.
    expect(fetchCards).not.toHaveBeenCalled()
  })

  it('shows read-state corrections for a read issue and no rating segment when unrated', () => {
    renderRow({
      cardsByIssue: new Map([[162, cardFor('read', null)]]),
      issue: readIssue,
    })
    const trigger = within(rowElement()).getByRole('button', {
      name: 'Reading and ComicVine match actions for Daredevil #162',
    })
    expect(trigger).toHaveTextContent('Read · Read / Rate / Match')
    expect(trigger).not.toHaveTextContent('Rated')
  })

  it('keeps bulk selection and deep-link focus behavior on the compact row', () => {
    const handleToggleIssueSelection = vi.fn()
    const setDeepLinkedIssueId = vi.fn()
    const { unmount } = renderRow({
      bulkSelectMode: true,
      selectedIssueIds: new Set([162]),
      handleToggleIssueSelection,
      deepLinkedIssueId: 162,
      setDeepLinkedIssueId,
    })
    const row = rowElement()
    expect(row).toHaveClass('issue-deep-link-target')
    const checkbox = within(row).getByRole('checkbox', { name: 'Select issue #162' })
    expect(checkbox).toBeChecked()
    fireEvent.click(checkbox)
    expect(handleToggleIssueSelection).toHaveBeenCalledExactlyOnceWith(162)
    fireEvent.blur(row)
    expect(setDeepLinkedIssueId).toHaveBeenCalledExactlyOnceWith(null)
    unmount()
  })

  it('keeps collapsed and disclosed controls at accessible touch targets', async () => {
    const user = userEvent.setup()
    renderRow()
    const row = rowElement()
    const trigger = within(row).getByRole('button', {
      name: 'Reading and ComicVine match actions for Daredevil #162',
    })
    expect(trigger).toHaveClass('min-h-11')
    expect(detailsToggle()).toHaveClass('min-h-11', 'sm:min-h-9')
    await user.click(detailsToggle())
    const details = screen.getByTestId('issue-details-162')
    expect(within(details).getByRole('button', { name: 'Edit tags for issue #162' }))
      .toHaveClass('min-h-11', 'sm:min-h-9')
    expect(within(details).getByTestId('cbl-comic-162-open'))
      .toHaveClass('min-h-11', 'sm:min-h-9')
  })

  it.each([
    { width: 320, label: 'unread/unrated', issue: unreadIssue, card: cardFor('unread', null), status: 'Unread · Read / Rate / Match' },
    { width: 375, label: 'read/rated', issue: readIssue, card: cardFor('read', 4.5), status: 'Read · Rated 4.5 · Read / Rate / Match' },
    { width: 390, label: 'unread/rated', issue: unreadIssue, card: cardFor('unread', 3.5), status: 'Unread · Rated 3.5 · Read / Rate / Match' },
    { width: 430, label: 'read/unrated', issue: readIssue, card: cardFor('read', null), status: 'Read · Read / Rate / Match' },
    { width: 1440, label: 'desktop', issue: readIssue, card: cardFor('read', 4.5), status: 'Read · Rated 4.5 · Read / Rate / Match' },
  ])('keeps the wrapping card hierarchy at $width px for $label', async ({ width, issue, card, status }) => {
    const user = userEvent.setup()
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: width })
    renderRow({ cardsByIssue: new Map([[162, card]]), issue })
    const row = rowElement()
    expect(row).toHaveClass('min-w-0')

    // SAFETY: the row renders exactly one primary flex child as its first element.
    const primaryRow = row.firstElementChild as HTMLElement
    expect(primaryRow).toHaveClass('flex', 'min-w-0', 'items-start', 'gap-2')
    const trigger = within(row).getByRole('button', {
      name: 'Reading and ComicVine match actions for Daredevil #162',
    })
    expect(trigger).toHaveClass('min-h-11', 'max-w-full')
    expect(trigger).toHaveClass('focus-visible:outline-none', 'focus-visible:ring-2', 'focus-visible:ring-[var(--theme-focus-ring)]')
    expect(trigger).toHaveTextContent(status)
    expect(within(row).queryByText('Read', { exact: true })).not.toBeInTheDocument()
    expect(within(row).queryByText('Unread', { exact: true })).not.toBeInTheDocument()
    expect(within(row).queryByText('#162')).not.toBeInTheDocument()
    expect(within(row).getAllByText('Daredevil #162')).toHaveLength(1)
    expect(within(row).getByText('Daredevil #162')).toHaveClass('break-words')

    const toggle = detailsToggle()
    expect(toggle).toHaveClass('min-h-11', 'shrink-0', 'sm:min-h-9')
    await user.click(toggle)
    const details = screen.getByTestId('issue-details-162')
    expect(details).toHaveClass('min-w-0')
    expect(within(details).getByText(/Mark Waid/)).toHaveClass('block', 'break-words')
    expect(within(details).getByText(/Frank Miller/)).toBeInTheDocument()
    expect(within(details).getByText('Born again').closest('ul')).toHaveClass('flex', 'max-w-full', 'flex-wrap')
    // SAFETY: the Edit tags button is rendered inside the details action row.
    const actionRow = within(details).getByRole('button', { name: 'Edit tags for issue #162' }).parentElement as HTMLElement
    expect(actionRow).toHaveClass('flex', 'min-w-0', 'flex-wrap', 'items-center', 'gap-2')
  })

  it.each(['{Enter}', '[Space]'])('toggles Details with %s and keeps focus-visible affordances', async (key) => {
    const user = userEvent.setup()
    renderRow()
    const row = rowElement()
    const trigger = within(row).getByRole('button', {
      name: 'Reading and ComicVine match actions for Daredevil #162',
    })
    expect(trigger).toHaveClass('focus-visible:ring-[var(--theme-focus-ring)]')

    const toggle = detailsToggle()
    toggle.focus()
    expect(toggle).toHaveFocus()
    await user.keyboard(key)
    const openToggle = within(row).getByRole('button', { name: 'Hide details for issue #162' })
    expect(openToggle).toHaveAttribute('aria-expanded', 'true')
    expect(openToggle).toHaveFocus()
    const details = screen.getByTestId('issue-details-162')
    expect(openToggle).toHaveAttribute('aria-controls', details.id)
    expect(within(details).getByRole('button', { name: 'Edit tags for issue #162' })).toHaveClass('action-quiet')
    expect(within(details).getByTestId('cbl-comic-162-open'))
      .toHaveClass('focus-visible:ring-[var(--theme-focus-ring)]')

    await user.keyboard(key)
    const closedToggle = within(row).getByRole('button', { name: 'Show details for issue #162' })
    expect(closedToggle).toHaveAttribute('aria-expanded', 'false')
    expect(closedToggle).not.toHaveAttribute('aria-controls')
    expect(closedToggle).toHaveFocus()
    expect(screen.queryByTestId('issue-details-162')).not.toBeInTheDocument()
  })

  it('renders the same compact structure for an issue without credits or tags', async () => {
    const user = userEvent.setup()
    renderRow({
      issueCreatorsByIssueId: new Map(),
      seriesCreatorCredits: [],
      rowTags: undefined,
    })
    const row = rowElement()
    expect(within(row).getByText('Daredevil #162')).toBeInTheDocument()
    expect(screen.queryByTestId('issue-details-162')).not.toBeInTheDocument()
    await user.click(detailsToggle())
    const details = screen.getByTestId('issue-details-162')
    expect(within(details).queryByText(/^by /)).not.toBeInTheDocument()
    expect(within(details).getByRole('button', { name: 'Edit tags for issue #162' })).toBeInTheDocument()
  })
})

import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import api from '../services/api'
import { comicVineApi } from '../services/api-comicvine'
import { tagsApi } from '../services/api-tags'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'

import { installNetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter

const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
const intelligence = vi.spyOn(comicVineApi, 'getIssueIntelligence')
const effectiveTags = vi.spyOn(tagsApi, 'effectiveForIssue')
const issueIdentity = vi.spyOn(comicVineApi, 'getIssueIdentity')

const WOLVERINE_POSITION = 50
const WOLVERINE_ISSUE_ID = 100050
const LONG_TITLE = 'Ultimate Spider-Man: The Longest Night in the Ultimate Universe'

interface UltEntry {
  id: number
  position: number
  issue_id: number
  thread_id: number
  series_name: string
  issue_number: string
  status: string
  skipped: boolean
  is_checkpoint: boolean
  gate: 'none'
}

/** Synthetic 130-entry Ultimate-style list; Wolverine #1 sits at position 50. */
function ultimateEntries(): UltEntry[] {
  return Array.from({ length: 130 }, (_, index) => {
    const position = index + 1
    const isWolverine = position === WOLVERINE_POSITION
    return {
      id: 200000 + position,
      position: index,
      issue_id: 100000 + position,
      thread_id: isWolverine ? 7050 : 7000 + Math.floor(index / 10),
      series_name: isWolverine
        ? 'Ultimate Wolverine'
        : position === 49
          ? LONG_TITLE
          : `Ultimate Series ${Math.floor(index / 10) + 1}`,
      issue_number: isWolverine ? '1' : String(position),
      status: position < WOLVERINE_POSITION ? 'read' : 'unread',
      skipped: position === 35 || position === 75,
      is_checkpoint: position === 40,
      gate: 'none' as const,
    }
  })
}

function ultimateCard(entry: UltEntry): IssueCard {
  const isWolverine = entry.issue_id === WOLVERINE_ISSUE_ID
  return {
    issue_id: entry.issue_id,
    thread_id: entry.thread_id,
    thread_title: entry.series_name,
    issue_number: entry.issue_number,
    status: entry.status,
    rating: entry.position === 48 ? 4.5 : null,
    mapping_state: isWolverine ? 'unmapped' : 'confirmed',
    has_confirmed_identity: !isWolverine,
    cover_image_url: `https://example.test/covers/${entry.issue_id}.jpg`,
  }
}

function issueIds(fromPosition: number, toPosition: number): number[] {
  return Array.from(
    { length: toPosition - fromPosition + 1 },
    (_, offset) => 100000 + fromPosition + offset,
  )
}

function rowFor(titleElement: HTMLElement): HTMLElement {
  const row = titleElement.closest('[data-testid="reading-list-entry"]')
  // SAFETY: titleElement is rendered inside a ReadingListEntryCard row in this test fixture.
  return row as HTMLElement
}

beforeEach(() => {
  vi.resetAllMocks()
  const entries = ultimateEntries()
  const byIssueId = new Map(entries.map((entry) => [entry.issue_id, entry]))
  fetchCards.mockImplementation(async (ids: readonly number[]) =>
    ids.flatMap((id) => {
      const entry = byIssueId.get(id)
      return entry ? [ultimateCard(entry)] : []
    }),
  )
  intelligence.mockResolvedValue({
    comicvine_issue_id: '1',
    comicvine_url: null,
    series_name: 'Ultimate Wolverine',
    series_id: 1,
    issue_number: '1',
    name: null,
    description: null,
    image_url: null,
    cover_date: null,
    store_date: null,
    creators: [],
    story_arcs: [],
    metadata_status: 'deep_fetched',
  })
  effectiveTags.mockResolvedValue({
    target_type: 'Issue',
    target_id: WOLVERINE_ISSUE_ID,
    direct_tags: [],
    effective_tags: [],
  })
  issueIdentity.mockResolvedValue({
    issue_id: WOLVERINE_ISSUE_ID,
    thread_id: 7050,
    thread_title: 'Ultimate Wolverine',
    has_confirmed_identity: false,
    comicvine_issue_id: null,
    confirmed_mappings: [],
    candidate_mappings: [],
    has_unresolved: false,
  })
  const servedList = {
    id: 9,
    user_id: 1,
    name: 'Ultimate Universe',
    description: '',
    mode: 'loose',
    issue_count: 130,
    entries,
    created_at: '2026-09-14T03:00:00Z',
    updated_at: '2026-09-14T03:00:00Z',
  }
  installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/reading-lists': () => ({ data: [
        { id: 9, name: 'Ultimate Universe', description: '', mode: 'loose', issue_count: 130, updated_at: '2026-09-14T03:00:00Z' },
      ] }),
      'GET /api/v2/reading-lists/9': () => ({ data: servedList }),
<<<<<<< HEAD
=======
      // The builder reads the saved reader projection for position/eligibility (#6737).
      'GET /api/v2/reading-lists/9/reader': () => ({ data: { entries: entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available', explanation: null })) } }),
>>>>>>> origin/main
      'GET /api/v2/reading-lists/issue-candidates': () => ({ data: [] }),
      'GET /api/v2/cblSources': () => ({ data: { items: [] } }),
    },
  })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('ReadingListEntryCard compact rows (#6736)', () => {
  it('renders the 130-entry Ultimate fixture as compact single-title rows, one 30-entry page at a time', async () => {
    const user = userEvent.setup()
    const client = new QueryClient({
      defaultOptions: {
        queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
        mutations: { retry: false },
      },
    })
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter><CustomCBLBuilder initialListId={9} lockListSelection /></MemoryRouter>
      </QueryClientProvider>,
    )

    // The editor opens on the progress page at the page size of 30. Skipped
    // entries are omitted from the displayed sequence (#6735), so the visible
    // page spans saved positions 31-61 without position 35. Card data arrives
    // in batches (the visible page, plus the series controls' whole-list
    // batch), never as a request per row.
    const wolverineRow = rowFor(await screen.findByText('Ultimate Wolverine #1'))
    expect(screen.getAllByTestId('reading-list-entry')).toHaveLength(30)
    await waitFor(() => expect(fetchCards).toHaveBeenCalledWith(
      issueIds(31, 61).filter((id) => id !== 100035),
    ))
    await waitFor(() => expect(fetchCards).toHaveBeenCalledWith(issueIds(1, 130)))
    expect(fetchCards.mock.calls.every(([ids]) => ids.length !== 1)).toBe(true)

    // Collapsed Wolverine row: one title, cover, original ordinal, read
    // status and the current-position cue; no authoring or shared-card DOM.
    expect(screen.getAllByText('Ultimate Wolverine #1')).toHaveLength(1)
    expect(within(wolverineRow).getByTestId('reading-list-entry-title')).toHaveTextContent('Ultimate Wolverine #1')
    expect(within(wolverineRow).getByText('50')).toBeInTheDocument()
    expect(wolverineRow).toHaveAttribute('aria-current', 'step')
    expect(within(wolverineRow).getByText('Up next')).toBeInTheDocument()
    expect(within(wolverineRow).getByText('Unread')).toBeInTheDocument()
    expect(within(wolverineRow).getByAltText('Cover for Ultimate Wolverine #1'))
      .toHaveAttribute('src', `https://example.test/covers/${WOLVERINE_ISSUE_ID}.jpg`)
    const toggle = within(wolverineRow).getByRole('button', { name: 'Show settings for Ultimate Wolverine #1' })
    expect(toggle).toHaveAttribute('aria-expanded', 'false')
    expect(toggle).toBeVisible()
    expect(within(wolverineRow).queryByLabelText('Wait behavior for Ultimate Wolverine #1')).not.toBeInTheDocument()
    expect(within(wolverineRow).queryByRole('button', { name: /^Mark .* checkpoint/ })).not.toBeInTheDocument()
    expect(within(wolverineRow).queryByRole('button', { name: 'Read now' })).not.toBeInTheDocument()
    expect(within(wolverineRow).queryByTestId('comic-issue-card')).not.toBeInTheDocument()
    expect(intelligence).not.toHaveBeenCalled()
    expect(effectiveTags).not.toHaveBeenCalled()
    expect(issueIdentity).not.toHaveBeenCalledWith(WOLVERINE_ISSUE_ID)

    // Skipped rows are omitted from the default sequence entirely (#6735):
    // no row, placeholder or skipped badge; both skipped issues surface only
    // through the explicit manage control. Read/checkpoint and long-title
    // read+rated rows stay legible collapsed.
    expect(screen.queryByText('Ultimate Series 4 #35')).not.toBeInTheDocument()
    expect(screen.queryByText('Skipped in this list')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Manage skipped issues \(2\)/ })).toBeInTheDocument()
    const checkpointRow = rowFor(screen.getByText('Ultimate Series 4 #40'))
    expect(within(checkpointRow).getByText('Checkpoint')).toBeInTheDocument()
    const longRow = rowFor(screen.getByText(`${LONG_TITLE} #49`))
    expect(within(longRow).getByTestId('reading-list-entry-title')).toHaveTextContent(`${LONG_TITLE} #49`)
    expect(within(longRow).getByText('Read · Rated 4.5')).toBeInTheDocument()

    // Intentional disclosure on this width reveals authoring and the shared
    // exact-issue card, still with one visible title and one cover, and with
    // the alias editor retired for this surface.
    await user.click(toggle)
    expect(within(wolverineRow).getByRole('button', { name: 'Hide settings for Ultimate Wolverine #1' }))
      .toHaveAttribute('aria-expanded', 'true')
    expect(within(wolverineRow).getByLabelText('Wait behavior for Ultimate Wolverine #1')).toBeInTheDocument()
    expect(within(wolverineRow).getByLabelText('Skip Ultimate Wolverine #1 in this list')).toBeInTheDocument()
    expect(within(wolverineRow).getByRole('button', { name: 'Mark Ultimate Wolverine #1 as crossover checkpoint' })).toBeInTheDocument()
    expect(within(wolverineRow).getByRole('button', { name: 'Move Ultimate Wolverine #1 earlier' })).toBeInTheDocument()
    expect(within(wolverineRow).getByRole('button', { name: 'Insert before' })).toBeInTheDocument()
    expect(within(wolverineRow).getByRole('button', { name: 'Read now' })).toBeInTheDocument()
    expect(within(wolverineRow).getByText('Not mapped')).toBeInTheDocument()
    expect(screen.getAllByText('Ultimate Wolverine #1')).toHaveLength(1)
    expect(within(wolverineRow).getAllByTestId('comic-issue-cover')).toHaveLength(1)
    expect(within(wolverineRow).queryByRole('button', { name: 'Add alias' })).not.toBeInTheDocument()
    expect(within(wolverineRow).queryByRole('button', { name: 'Edit alias' })).not.toBeInTheDocument()
    // Expanding alone still fetches no provider/tag details for this row.
    expect(intelligence).not.toHaveBeenCalled()
    expect(effectiveTags).not.toHaveBeenCalled()

    // Membership removal is named as such, distinct from ComicVine mapping.
    const removeMembership = within(wolverineRow).getByRole('button', { name: 'Remove Ultimate Wolverine #1 from this list' })
    expect(removeMembership).toHaveTextContent('Remove from this list')
    expect(within(wolverineRow).queryByRole('button', { name: 'Remove Ultimate Wolverine #1' })).not.toBeInTheDocument()

    // Draft move state survives collapse and re-expansion of the same row.
    await user.type(within(wolverineRow).getByLabelText('Move Ultimate Wolverine #1 to position'), '75')
    await user.click(within(wolverineRow).getByRole('button', { name: 'Hide settings for Ultimate Wolverine #1' }))
    expect(within(wolverineRow).queryByLabelText('Wait behavior for Ultimate Wolverine #1')).not.toBeInTheDocument()
    await user.click(within(wolverineRow).getByRole('button', { name: 'Show settings for Ultimate Wolverine #1' }))
    expect(within(wolverineRow).getByLabelText('Move Ultimate Wolverine #1 to position')).toHaveValue(75)

    // The next visible page is the next bounded batch of 30, without the
    // Wolverine row and without the second skipped entry (position 75).
    fireEvent.click(screen.getAllByRole('button', { name: 'Next 30' })[0])
    expect(screen.queryByText('Ultimate Wolverine #1')).not.toBeInTheDocument()
    expect(screen.queryByText('Ultimate Series 8 #75')).not.toBeInTheDocument()
    expect(screen.getAllByTestId('reading-list-entry')).toHaveLength(30)
    await waitFor(() => expect(fetchCards).toHaveBeenCalledWith(
      issueIds(62, 92).filter((id) => id !== 100075),
    ))
  })
})

import { QueryClient, QueryClientProvider, QueryObserver } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import {
  RollTagFiltersBar,
  RollTagFiltersClearButton,
} from '../pages/RollPage/components/RollTagFiltersBar'
import { queryKeys } from '../query/queryKeys'
import { rollTagFiltersApi, type RollTagFiltersResponse, type RollTagFiltersUpdate } from '../services/api-roll'
import { tagsApi, type Tag } from '../services/api-tags'

function tag(id: number, name: string): Tag {
  return {
    id,
    name,
    normalized_name: name.toLowerCase(),
    color: '#9CDBE9',
    scope: 'private',
    owner_user_id: 1,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
  }
}

const HORROR = tag(1, 'Horror')
const CAPES = tag(2, 'Capes')
const NOIR = tag(3, 'Noir')
const TAGS = [HORROR, CAPES, NOIR]

const NEUTRAL: RollTagFiltersResponse = { active: false, include_mode: 'any', include_tags: [], exclude_tags: [] }

/** The server's reply: saved filters echo the written ids in tag order. */
function savedFrom(update: RollTagFiltersUpdate): RollTagFiltersResponse {
  const include_tags = TAGS.filter((candidate) => update.include_tag_ids.includes(candidate.id))
  const exclude_tags = TAGS.filter((candidate) => update.exclude_tag_ids.includes(candidate.id))
  return {
    active: include_tags.length + exclude_tags.length > 0,
    include_mode: update.include_mode,
    include_tags,
    exclude_tags,
  }
}

let saved: RollTagFiltersResponse
const getFilters = vi.spyOn(rollTagFiltersApi, 'get')
const saveFilters = vi.spyOn(rollTagFiltersApi, 'save')
const listTags = vi.spyOn(tagsApi, 'list')

beforeEach(() => {
  saved = NEUTRAL
  getFilters.mockImplementation(async () => saved)
  saveFilters.mockImplementation(async (update) => {
    saved = savedFrom(update)
    return saved
  })
  listTags.mockResolvedValue({ tags: TAGS })
})

afterEach(() => {
  vi.clearAllMocks()
})

/** A client whose die-state and eligible-pool queries are observed, so a save refetches them. */
function renderWithRollResources(ui: React.ReactNode) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const dieState = vi.fn(async () => ({ die: 6 }))
  const eligible = vi.fn(async () => ({ issue_ids: [1] }))
  const observers = [
    new QueryObserver(queryClient, { queryKey: queryKeys.roll.dieState(), queryFn: dieState }),
    new QueryObserver(queryClient, { queryKey: queryKeys.roll.eligibleIssueIdsAll(), queryFn: eligible }),
  ]
  const unsubscribers = observers.map((observer) => observer.subscribe(() => undefined))
  render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>{ui}</MemoryRouter>
    </QueryClientProvider>,
  )
  return { queryClient, dieState, eligible, cleanup: () => unsubscribers.forEach((stop) => stop()) }
}

function roleButton(tagName: string, role: 'Off' | 'Include' | 'Exclude') {
  return within(screen.getByRole('group', { name: `${tagName} filter` })).getByRole('button', { name: role })
}

/** The one Filters trigger (#6938); its name gains the active count when filters are saved. */
async function filtersTrigger() {
  return screen.findByRole('button', { name: /^Filters/ })
}

async function openFilters() {
  fireEvent.click(await filtersTrigger())
  return screen.findByRole('dialog', { name: 'Roll filters' })
}

describe('RollTagFiltersBar (#6512)', () => {
  it('saves include tags, ALL mode and excludes once and refetches die-state and eligible ids once each', async () => {
    const { dieState, eligible, cleanup } = renderWithRollResources(<RollTagFiltersBar />)
    await filtersTrigger()
    await waitFor(() => expect(dieState).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(eligible).toHaveBeenCalledTimes(1))

    await openFilters()
    fireEvent.click(screen.getByRole('button', { name: 'Filter by tag' }))
    await screen.findByRole('group', { name: 'Horror filter' })
    fireEvent.click(roleButton('Horror', 'Include'))
    fireEvent.click(roleButton('Capes', 'Include'))
    fireEvent.click(roleButton('Noir', 'Exclude'))
    fireEvent.click(screen.getByRole('button', { name: 'Match all' }))
    expect(roleButton('Noir', 'Exclude')).toHaveAttribute('aria-pressed', 'true')

    fireEvent.click(screen.getByRole('button', { name: 'Save tag filters' }))

    const active = await screen.findByRole('list', { name: 'Active Roll tag filters' })
    expect(active).toHaveTextContent('All of')
    expect(active).toHaveTextContent('Horror')
    expect(active).toHaveTextContent('Capes')
    expect(active).toHaveTextContent('Excluding')
    expect(active).toHaveTextContent('Noir')
    expect(saveFilters).toHaveBeenCalledTimes(1)
    expect(saveFilters).toHaveBeenCalledWith({ include_tag_ids: [1, 2], exclude_tag_ids: [3], include_mode: 'all' })
    await waitFor(() => expect(dieState).toHaveBeenCalledTimes(2))
    await waitFor(() => expect(eligible).toHaveBeenCalledTimes(2))
    expect(getFilters).toHaveBeenCalledTimes(1)
    cleanup()
  })

  it('uses the complete save projection without any follow-up GETs', async () => {
    const pool = {
      die: 6, issue_ids: [10], thread_ids: [1], pool_reason: 'ready' as const,
      graph_status: 'ok' as const, pool_version: 7,
      face_plan: { die: 6, comic_count: 1, requires_roll: false, resolving_faces: [1],
        faces: [{ number: 1, kind: 'comic' as const, thread_id: 1, issue_id: 10 }] },
    }
    const die = { die: 6, default_die: 6, ladder: [2, 4, 6], last_roll: null }
    saveFilters.mockImplementationOnce(async update => ({
      ...savedFrom(update), die_state: die, eligible_issue_ids: pool,
      pool_version: 7, snoozed_thread_ids: [],
    }))
    const { queryClient, dieState, eligible, cleanup } = renderWithRollResources(<RollTagFiltersBar />)
    await filtersTrigger()
    await waitFor(() => expect(dieState).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(eligible).toHaveBeenCalledTimes(1))
    await openFilters()
    fireEvent.click(screen.getByRole('button', { name: 'Filter by tag' }))
    await screen.findByRole('group', { name: 'Horror filter' })
    fireEvent.click(roleButton('Horror', 'Include'))
    fireEvent.click(screen.getByRole('button', { name: 'Save tag filters' }))
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.roll.eligibleIssueIdsAll())).toEqual(pool))
    expect(queryClient.getQueryData(queryKeys.roll.dieState())).toEqual(die)
    expect(dieState).toHaveBeenCalledTimes(1)
    expect(eligible).toHaveBeenCalledTimes(1)
    cleanup()
  })

  it('moving a tag from include to exclude keeps it in one role only', async () => {
    renderWithRollResources(<RollTagFiltersBar />)
    await openFilters()
    fireEvent.click(await screen.findByRole('button', { name: 'Filter by tag' }))
    await screen.findByRole('group', { name: 'Horror filter' })
    fireEvent.click(roleButton('Horror', 'Include'))
    fireEvent.click(roleButton('Horror', 'Exclude'))
    fireEvent.click(screen.getByRole('button', { name: 'Save tag filters' }))
    await screen.findByRole('list', { name: 'Active Roll filters' })
    expect(saveFilters).toHaveBeenCalledWith({ include_tag_ids: [], exclude_tag_ids: [1], include_mode: 'any' })
  })

  it('Reset returns the draft to the saved filters and Cancel writes nothing', async () => {
    saved = savedFrom({ include_tag_ids: [1], exclude_tag_ids: [], include_mode: 'any' })
    renderWithRollResources(<RollTagFiltersBar />)
    await openFilters()
    fireEvent.click(await screen.findByRole('button', { name: 'Edit tag filters' }))
    await screen.findByRole('group', { name: 'Capes filter' })
    expect(screen.getByRole('button', { name: 'Save tag filters' })).toBeDisabled()

    fireEvent.click(roleButton('Capes', 'Exclude'))
    expect(screen.getByRole('button', { name: 'Save tag filters' })).toBeEnabled()
    fireEvent.click(screen.getByRole('button', { name: 'Reset' }))
    expect(roleButton('Capes', 'Off')).toHaveAttribute('aria-pressed', 'true')
    expect(roleButton('Horror', 'Include')).toHaveAttribute('aria-pressed', 'true')

    fireEvent.click(roleButton('Noir', 'Exclude'))
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByTestId('roll-tag-filters-editor')).not.toBeInTheDocument()
    expect(screen.getByRole('list', { name: 'Active Roll filters' })).not.toHaveTextContent('Noir')
    expect(saveFilters).not.toHaveBeenCalled()
  })

  it('Clear removes the saved filters in one write', async () => {
    saved = savedFrom({ include_tag_ids: [], exclude_tag_ids: [3], include_mode: 'any' })
    renderWithRollResources(<RollTagFiltersBar />)
    await openFilters()
    fireEvent.click(await screen.findByRole('button', { name: 'Clear tag filters' }))
    await screen.findByText('No tag filters')
    expect(screen.queryByRole('list', { name: 'Active Roll filters' })).not.toBeInTheDocument()
    expect(saveFilters).toHaveBeenCalledTimes(1)
    expect(saveFilters).toHaveBeenCalledWith({ include_tag_ids: [], exclude_tag_ids: [], include_mode: 'any' })
  })

  it('a failed save keeps the draft open and reports the failure', async () => {
    saveFilters.mockRejectedValueOnce(new Error('offline'))
    renderWithRollResources(<RollTagFiltersBar />)
    await openFilters()
    fireEvent.click(await screen.findByRole('button', { name: 'Filter by tag' }))
    await screen.findByRole('group', { name: 'Horror filter' })
    fireEvent.click(roleButton('Horror', 'Exclude'))
    fireEvent.click(screen.getByRole('button', { name: 'Save tag filters' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Tag filters were not saved')
    expect(screen.getByTestId('roll-tag-filters-editor')).toBeInTheDocument()
    expect(roleButton('Horror', 'Exclude')).toHaveAttribute('aria-pressed', 'true')
  })

  it('the filtered-out empty state shows the truthful reason and clears the saved filters', async () => {
    saved = savedFrom({ include_tag_ids: [], exclude_tag_ids: [1, 2, 3], include_mode: 'any' })
    // The Filters bar now rides in the idle toolbar (#6941), beside the pool
    // rather than inside it; the filtered-out state keeps its own clear action.
    renderWithRollResources(
      <>
        <RollTagFiltersBar />
        <ThreadPool
          pool={[]}
          isRatingView={false}
          selectedThreadId={null}
          emptyPoolReason="all_filtered_out"
          snoozedThreads={[]}
          snoozedExpanded={false}
          onThreadClick={() => {}}
          onUnsnooze={() => {}}
          onToggleSnoozed={() => {}}
          unsnoozeIsPending={false}
          filteredOutAction={<RollTagFiltersClearButton />}
        />
      </>,
    )
    expect(screen.getByText(/every series is filtered out/i)).toBeInTheDocument()
    expect(screen.queryByText(/Nothing to roll yet/i)).not.toBeInTheDocument()
    expect(await screen.findByRole('button', { name: 'Filters, 3 active' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Clear tag filters' }))
    await screen.findByRole('button', { name: 'Filters' })
    expect(saveFilters).toHaveBeenCalledTimes(1)
  })
})

describe('Roll Filters control (#6938)', () => {
  it('shows only the Filters trigger in the neutral state', async () => {
    renderWithRollResources(<RollTagFiltersBar />)
    const trigger = await filtersTrigger()
    expect(trigger).toHaveAccessibleName('Filters')
    expect(trigger).toHaveAttribute('aria-expanded', 'false')
    expect(screen.queryByText('No tag filters')).not.toBeInTheDocument()
    expect(screen.queryByRole('list', { name: 'Active Roll filters' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Filter by tag' })).not.toBeInTheDocument()
  })

  it('counts active filters on the trigger and removes one chip in one write', async () => {
    saved = savedFrom({ include_tag_ids: [1, 2], exclude_tag_ids: [3], include_mode: 'any' })
    renderWithRollResources(<RollTagFiltersBar />)
    expect(await screen.findByRole('button', { name: 'Filters, 3 active' })).toBeInTheDocument()
    const dialog = await openFilters()
    const active = within(dialog).getByRole('list', { name: 'Active Roll tag filters' })
    expect(active).toHaveTextContent('Any of')
    expect(active).toHaveTextContent('Excluding')

    fireEvent.click(within(active).getByRole('button', { name: 'Remove Capes filter' }))
    await screen.findByRole('button', { name: 'Filters, 2 active' })
    expect(saveFilters).toHaveBeenCalledTimes(1)
    expect(saveFilters).toHaveBeenCalledWith({ include_tag_ids: [1], exclude_tag_ids: [3], include_mode: 'any' })
  })

  it('closing the panel discards an open draft and returns focus to the trigger', async () => {
    saved = savedFrom({ include_tag_ids: [1], exclude_tag_ids: [], include_mode: 'any' })
    renderWithRollResources(<RollTagFiltersBar />)
    const trigger = await filtersTrigger()
    const dialog = await openFilters()
    expect(trigger).toHaveAttribute('aria-expanded', 'true')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Edit tag filters' }))
    await screen.findByRole('group', { name: 'Noir filter' })
    fireEvent.click(roleButton('Noir', 'Exclude'))

    fireEvent.keyDown(document, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Roll filters' })).not.toBeInTheDocument())
    await waitFor(() => expect(trigger).toHaveFocus())
    expect(trigger).toHaveAttribute('aria-expanded', 'false')
    expect(saveFilters).not.toHaveBeenCalled()

    await openFilters()
    expect(screen.queryByTestId('roll-tag-filters-editor')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Edit tag filters' })).toBeInTheDocument()
  })

  it('returns focus to Filters when the toolbar shortcut removes the last chip', async () => {
    saved = savedFrom({ include_tag_ids: [1], exclude_tag_ids: [], include_mode: 'any' })
    renderWithRollResources(<RollTagFiltersBar />)
    const remove = await screen.findByRole('button', { name: 'Remove Horror filter' })
    remove.focus()
    expect(remove).toHaveFocus()
    fireEvent.click(remove, { detail: 0 })
    expect(await screen.findByRole('button', { name: 'Filters' })).toHaveFocus()
    expect(screen.queryByRole('button', { name: 'Remove Horror filter' })).not.toBeInTheDocument()
    expect(saveFilters).toHaveBeenCalledTimes(1)
    expect(saveFilters).toHaveBeenCalledWith({ include_tag_ids: [], exclude_tag_ids: [], include_mode: 'any' })
  })

  it('a failed chip removal stays visible with the panel closed', async () => {
    saved = savedFrom({ include_tag_ids: [1], exclude_tag_ids: [], include_mode: 'any' })
    saveFilters.mockRejectedValueOnce(new Error('offline'))
    renderWithRollResources(<RollTagFiltersBar />)
    fireEvent.click(await screen.findByRole('button', { name: 'Remove Horror filter' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Tag filters were not saved')
    expect(screen.getByRole('list', { name: 'Active Roll filters' })).toHaveTextContent('Horror')
  })
})

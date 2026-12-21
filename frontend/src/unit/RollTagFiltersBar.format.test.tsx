import { QueryClient, QueryClientProvider, QueryObserver } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { RollTagFiltersBar } from '../pages/RollPage/components/RollTagFiltersBar'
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

// The first catalog page: 100 story-arc tags that sort before `physical`.
const ARCS = Array.from({ length: 100 }, (_, index) => tag(index + 1, `arc:${String(index).padStart(3, '0')}`))
const PHYSICAL = tag(500, 'physical')
const HORROR = tag(501, 'Horror')
const ALL_TAGS = [...ARCS, PHYSICAL, HORROR]

const NEUTRAL: RollTagFiltersResponse = { active: false, include_mode: 'any', include_tags: [], exclude_tags: [] }

function savedFrom(update: RollTagFiltersUpdate): RollTagFiltersResponse {
  const include_tags = ALL_TAGS.filter((candidate) => update.include_tag_ids.includes(candidate.id))
  const exclude_tags = ALL_TAGS.filter((candidate) => update.exclude_tag_ids.includes(candidate.id))
  return { active: include_tags.length + exclude_tags.length > 0, include_mode: update.include_mode, include_tags, exclude_tags }
}

let saved: RollTagFiltersResponse
let hasPhysical: boolean

const ELIGIBLE_ISSUES = [
  { id: 10, tags: [500] },
  { id: 11, tags: [501] },
  { id: 12, tags: [500, 501] },
  { id: 13, tags: [] },
]

/** The eligible pool a saved filter set implies, mirroring the Roll engine rules. */
function computeEligibleIssueIds(filters: RollTagFiltersResponse): number[] {
  const include = filters.include_tags.map((tag) => tag.id)
  const exclude = filters.exclude_tags.map((tag) => tag.id)
  return ELIGIBLE_ISSUES.flatMap((issue) => {
    if (issue.tags.some((tagId) => exclude.includes(tagId))) return []
    if (include.length === 0) return [issue.id]
    const matches = filters.include_mode === 'all'
      ? include.every((tagId) => issue.tags.includes(tagId))
      : include.some((tagId) => issue.tags.includes(tagId))
    return matches ? [issue.id] : []
  })
}

function eligibleQueryFn() {
  return vi.fn(async () => {
    const issue_ids = computeEligibleIssueIds(saved)
    return { die: 6, issue_ids, thread_ids: issue_ids, pool_reason: 'ready', graph_status: 'ok' }
  })
}

function observeEligible() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const observer = new QueryObserver(queryClient, {
    queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    queryFn: eligibleQueryFn(),
  })
  const unsubscribe = observer.subscribe(() => undefined)
  return { queryClient, observer, unsubscribe }
}

const saveFilters = vi.spyOn(rollTagFiltersApi, 'save')
const listTags = vi.spyOn(tagsApi, 'list')
const getFilters = vi.spyOn(rollTagFiltersApi, 'get')

beforeEach(() => {
  saved = NEUTRAL
  hasPhysical = true
  getFilters.mockImplementation(async () => saved)
  saveFilters.mockImplementation(async (update) => {
    saved = savedFrom(update)
    return saved
  })
  listTags.mockImplementation(async (search?: string) => {
    if (search === undefined) return { tags: ARCS }
    const term = search.toLowerCase()
    const pool = hasPhysical ? ALL_TAGS : ALL_TAGS.filter((candidate) => candidate !== PHYSICAL)
    return { tags: pool.filter((candidate) => candidate.normalized_name.includes(term)) }
  })
})

afterEach(() => {
  vi.clearAllMocks()
})

function renderBar(queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })) {
  render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <RollTagFiltersBar />
      </MemoryRouter>
    </QueryClientProvider>,
  )
  return queryClient
}

/** Open the one Filters panel (#6938), where the format control and tag editor live. */
async function openFilters() {
  fireEvent.click(await screen.findByRole('button', { name: /^Filters/ }))
  return screen.findByRole('dialog', { name: 'Roll filters' })
}

function formatButton(name: 'All' | 'Physical' | 'Digital') {
  return within(screen.getByRole('group', { name: 'Reading format' })).getByRole('button', { name })
}

describe('Roll reading format and tag search (#6776)', () => {
  it('finds physical past 100 arc tags and saves Physical, Digital and All in one click each', async () => {
    renderBar()
    await openFilters()
    await screen.findByRole('group', { name: 'Reading format' })
    expect(formatButton('All')).toHaveAttribute('aria-pressed', 'true')

    fireEvent.click(formatButton('Physical'))
    await waitFor(() => expect(formatButton('Physical')).toHaveAttribute('aria-pressed', 'true'))
    expect(saveFilters).toHaveBeenLastCalledWith({ include_tag_ids: [500], exclude_tag_ids: [], include_mode: 'any' })

    fireEvent.click(formatButton('Digital'))
    await waitFor(() => expect(formatButton('Digital')).toHaveAttribute('aria-pressed', 'true'))
    expect(saveFilters).toHaveBeenLastCalledWith({ include_tag_ids: [], exclude_tag_ids: [500], include_mode: 'any' })

    fireEvent.click(formatButton('All'))
    await screen.findByText('No tag filters')
    expect(saveFilters).toHaveBeenLastCalledWith({ include_tag_ids: [], exclude_tag_ids: [], include_mode: 'any' })
    expect(saveFilters).toHaveBeenCalledTimes(3)
  })

  it('keeps unrelated filters and asks before turning Match any into Match all', async () => {
    saved = savedFrom({ include_tag_ids: [1, 501], exclude_tag_ids: [2], include_mode: 'any' })
    renderBar()
    await openFilters()
    await screen.findByRole('group', { name: 'Reading format' })
    fireEvent.click(formatButton('Physical'))
    const prompt = await screen.findByRole('alert')
    expect(prompt).toHaveTextContent('your 2 other include tags')
    expect(saveFilters).not.toHaveBeenCalled()

    fireEvent.click(within(prompt).getByRole('button', { name: 'Keep current filters' }))
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    expect(saveFilters).not.toHaveBeenCalled()

    fireEvent.click(formatButton('Physical'))
    fireEvent.click(within(await screen.findByRole('alert')).getByRole('button', { name: 'Use Match all' }))
    await waitFor(() => expect(saveFilters).toHaveBeenCalledTimes(1))
    expect(saveFilters).toHaveBeenCalledWith({ include_tag_ids: [1, 501, 500], exclude_tag_ids: [2], include_mode: 'all' })
    await waitFor(() => expect(formatButton('Physical')).toHaveAttribute('aria-pressed', 'true'))
  })

  it('drops a pending Match all prompt when the editor is canceled or the draft changes', async () => {
    saved = savedFrom({ include_tag_ids: [1, 501], exclude_tag_ids: [], include_mode: 'any' })
    renderBar()
    await openFilters()
    fireEvent.click(await screen.findByRole('button', { name: 'Edit tag filters' }))
    fireEvent.click(formatButton('Physical'))
    expect(await screen.findByRole('alert')).toHaveTextContent('your 2 other include tags')

    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    expect(saveFilters).not.toHaveBeenCalled()

    fireEvent.click(await screen.findByRole('button', { name: 'Edit tag filters' }))
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    fireEvent.click(formatButton('Physical'))
    expect(await screen.findByRole('alert')).toBeInTheDocument()

    fireEvent.click(within(screen.getByRole('group', { name: 'arc:001 filter' })).getByRole('button', { name: 'Include' }))
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Reset' }))
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })

  it('refetches the actual eligible pool implied by each saved format and clear', async () => {
    const { queryClient, observer, unsubscribe } = observeEligible()
    renderBar(queryClient)
    await openFilters()
    await screen.findByRole('group', { name: 'Reading format' })
    await waitFor(() => expect(observer.getCurrentResult().data?.issue_ids).toEqual([10, 11, 12, 13]))

    fireEvent.click(formatButton('Physical'))
    await waitFor(() => expect(observer.getCurrentResult().data?.issue_ids).toEqual([10, 12]))
    fireEvent.click(formatButton('Digital'))
    await waitFor(() => expect(observer.getCurrentResult().data?.issue_ids).toEqual([11, 13]))
    fireEvent.click(formatButton('All'))
    await waitFor(() => expect(observer.getCurrentResult().data?.issue_ids).toEqual([10, 11, 12, 13]))
    unsubscribe()
  })

  it('refetches eligible IDs combining the format with unrelated filters', async () => {
    saved = savedFrom({ include_tag_ids: [501], exclude_tag_ids: [], include_mode: 'any' })
    const { queryClient, observer, unsubscribe } = observeEligible()
    renderBar(queryClient)
    await openFilters()
    await screen.findByRole('group', { name: 'Reading format' })
    await waitFor(() => expect(observer.getCurrentResult().data?.issue_ids).toEqual([11, 12]))

    fireEvent.click(formatButton('Physical'))
    fireEvent.click(within(await screen.findByRole('alert')).getByRole('button', { name: 'Use Match all' }))
    await waitFor(() => expect(observer.getCurrentResult().data?.issue_ids).toEqual([12]))
    expect(saveFilters).toHaveBeenLastCalledWith({ include_tag_ids: [501, 500], exclude_tag_ids: [], include_mode: 'all' })

    fireEvent.click(formatButton('Digital'))
    await waitFor(() => expect(observer.getCurrentResult().data?.issue_ids).toEqual([11]))
    fireEvent.click(formatButton('All'))
    await waitFor(() => expect(observer.getCurrentResult().data?.issue_ids).toEqual([11, 12]))
    unsubscribe()
  })

  it('keeps the format control and editor usable at a phone width', async () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 390 })
    window.dispatchEvent(new Event('resize'))
    renderBar()
    await openFilters()
    const group = await screen.findByRole('group', { name: 'Reading format' })
    expect(group).toHaveClass('flex-wrap')
    for (const name of ['All', 'Physical', 'Digital'] as const) {
      expect(formatButton(name)).toHaveClass('min-h-11')
    }

    fireEvent.click(screen.getByRole('button', { name: 'Filter by tag' }))
    expect(await screen.findByLabelText('Search tags')).toHaveClass('w-full', 'min-h-11', 'text-base')
    const row = (await screen.findByRole('group', { name: 'arc:000 filter' })).closest('li')
    expect(row).not.toBeNull()
    expect(row).toHaveClass('flex-wrap')
    expect(screen.getByTestId('roll-tag-filters-editor')).toHaveClass('space-y-3')
  })

  it('says when physical is only one of several Match any tags', async () => {
    saved = savedFrom({ include_tag_ids: [500, 501], exclude_tag_ids: [], include_mode: 'any' })
    renderBar()
    await openFilters()
    expect(await screen.findByText(/digital comics can still roll/i)).toBeInTheDocument()
    expect(formatButton('Physical')).toHaveAttribute('aria-pressed', 'false')
  })

  it('search finds tags beyond the first page and selected tags stay visible', async () => {
    saved = savedFrom({ include_tag_ids: [501], exclude_tag_ids: [], include_mode: 'any' })
    renderBar()
    await openFilters()
    fireEvent.click(await screen.findByRole('button', { name: 'Edit tag filters' }))
    const selectedList = await screen.findByRole('list', { name: 'Selected tags' })
    expect(selectedList).toHaveTextContent('Horror')

    fireEvent.change(screen.getByLabelText('Search tags'), { target: { value: 'phys' } })
    await waitFor(() => expect(screen.getByRole('list', { name: 'Tags' })).toHaveTextContent('physical'))
    expect(screen.getByRole('list', { name: 'Tags' })).not.toHaveTextContent('arc:000')
    expect(screen.getByRole('list', { name: 'Selected tags' })).toHaveTextContent('Horror')
    expect(listTags).toHaveBeenCalledWith('phys')

    fireEvent.click(within(screen.getByRole('group', { name: 'physical filter' })).getByRole('button', { name: 'Exclude' }))
    fireEvent.click(screen.getByRole('button', { name: 'Save tag filters' }))
    await waitFor(() => expect(saveFilters).toHaveBeenCalledTimes(1))
    expect(saveFilters).toHaveBeenCalledWith({ include_tag_ids: [501], exclude_tag_ids: [500], include_mode: 'any' })
  })

  it('shows no format control when the reader has no physical tag', async () => {
    hasPhysical = false
    renderBar()
    await openFilters()
    await screen.findByText('No tag filters')
    await waitFor(() => expect(listTags).toHaveBeenCalledWith('physical'))
    expect(screen.queryByRole('group', { name: 'Reading format' })).not.toBeInTheDocument()
  })
})

describe('Roll Filters chips with a reading format (#6938)', () => {
  it('shows a Physical format chip without repeating the physical tag and removes it in one write', async () => {
    saved = savedFrom({ include_tag_ids: [500], exclude_tag_ids: [2], include_mode: 'any' })
    renderBar()
    const trigger = await screen.findByRole('button', { name: 'Filters, 2 active' })
    await openFilters()
    const active = screen.getByRole('list', { name: 'Active Roll tag filters' })
    expect(active).toHaveTextContent('Physical only')
    expect(within(active).queryByRole('button', { name: 'Remove physical filter' })).not.toBeInTheDocument()
    expect(trigger).toBeInTheDocument()

    fireEvent.click(within(active).getByRole('button', { name: 'Remove Physical only filter' }))
    await waitFor(() => expect(saveFilters).toHaveBeenCalledTimes(1))
    expect(saveFilters).toHaveBeenCalledWith({ include_tag_ids: [], exclude_tag_ids: [2], include_mode: 'any' })
  })

  it('shows Digital as one format chip, not an excluded physical tag', async () => {
    saved = savedFrom({ include_tag_ids: [], exclude_tag_ids: [500], include_mode: 'any' })
    renderBar()
    await screen.findByRole('button', { name: 'Filters, 1 active' })
    const active = screen.getByRole('list', { name: 'Active Roll filters' })
    expect(active).toHaveTextContent('Digital only')
    expect(active).not.toHaveTextContent('Excluding')
  })

  it('keeps physical as an ordinary tag chip when it is one of several Match any tags', async () => {
    saved = savedFrom({ include_tag_ids: [500, 501], exclude_tag_ids: [], include_mode: 'any' })
    renderBar()
    await screen.findByRole('button', { name: 'Filters, 2 active' })
    await openFilters()
    const active = screen.getByRole('list', { name: 'Active Roll tag filters' })
    expect(active).not.toHaveTextContent('Physical only')
    expect(within(active).getByRole('button', { name: 'Remove physical filter' })).toBeInTheDocument()
  })
})

import { QueryClient, QueryClientProvider, QueryObserver } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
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

function formatButton(name: 'All' | 'Physical' | 'Digital') {
  return within(screen.getByRole('group', { name: 'Reading format' })).getByRole('button', { name })
}

describe('Roll reading format and tag search (#6776)', () => {
  it('finds physical past 100 arc tags and saves Physical, Digital and All in one click each', async () => {
    renderBar()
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

  it('says when physical is only one of several Match any tags', async () => {
    saved = savedFrom({ include_tag_ids: [500, 501], exclude_tag_ids: [], include_mode: 'any' })
    renderBar()
    expect(await screen.findByText(/digital comics can still roll/i)).toBeInTheDocument()
    expect(formatButton('Physical')).toHaveAttribute('aria-pressed', 'false')
  })

  it('search finds tags beyond the first page and selected tags stay visible', async () => {
    saved = savedFrom({ include_tag_ids: [501], exclude_tag_ids: [], include_mode: 'any' })
    renderBar()
    fireEvent.click(await screen.findByRole('button', { name: 'Edit tag filters' }))
    const selectedList = await screen.findByRole('list', { name: 'Selected tags' })
    expect(selectedList).toHaveTextContent('Horror')

    fireEvent.change(screen.getByLabelText('Search tags'), { target: { value: 'phys' } })
    await waitFor(() => expect(screen.getByRole('list', { name: 'Tags' })).toHaveTextContent('physical'), { timeout: 2000 })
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
    await screen.findByText('No tag filters')
    await waitFor(() => expect(listTags).toHaveBeenCalledWith('physical'))
    expect(screen.queryByRole('group', { name: 'Reading format' })).not.toBeInTheDocument()
  })
})

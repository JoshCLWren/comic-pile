import { fireEvent, render, screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { RollTagFiltersBar } from '../pages/RollPage/components/RollTagFiltersBar'
import type { RollTagFilters } from '../types/rollBootstrap'
import type { Tag } from '../services/api-tags'

type RollTagFiltersState = {
  data: RollTagFilters | null
  isError: boolean
}

const mocks = vi.hoisted(() => {
  const tags: Tag[] = []
  const filters: RollTagFiltersState = {
    data: {
      include_mode: 'any',
      include_tags: [],
      exclude_tags: [],
      active: false,
    },
    isError: false,
  }
  return { mutateAsync: vi.fn(), filters, tags }
})

vi.mock('../hooks/useRollTagFilters', () => ({
  useRollTagFilters: () => mocks.filters,
  useUpdateRollTagFilters: () => ({ mutateAsync: mocks.mutateAsync, isPending: false }),
}))

vi.mock('../hooks/useTags', () => ({
  useTags: () => ({ data: { tags: mocks.tags } }),
}))

function tag(id: number, name: string): Tag {
  return {
    id,
    name,
    normalized_name: name.toLowerCase(),
    scope: 'global',
    owner_user_id: null,
    color: '#DC2626',
    created_at: '2026-12-04T00:00:00Z',
    updated_at: '2026-12-04T00:00:00Z',
  }
}

const keep = tag(4, 'Keep')
const drop = tag(9, 'Drop')

beforeEach(() => {
  mocks.mutateAsync.mockReset().mockResolvedValue(undefined)
  mocks.tags = [keep, drop]
  mocks.filters = {
    data: {
      include_mode: 'any',
      include_tags: [],
      exclude_tags: [],
      active: false,
    },
    isError: false,
  }
})

describe('RollTagFiltersBar (#5962)', () => {
  it('offers the editor while the constraint is neutral', () => {
    render(<RollTagFiltersBar />)
    expect(screen.getByRole('button', { name: 'Filter by tag' })).toBeInTheDocument()
    expect(screen.queryByTestId('roll-tag-filters-clear')).not.toBeInTheDocument()
  })

  it('keeps active include/exclude filters visible and clears them explicitly', () => {
    mocks.filters = {
      data: {
        include_mode: 'all',
        include_tags: [keep],
        exclude_tags: [drop],
        active: true,
      },
      isError: false,
    }
    render(<RollTagFiltersBar />)
    expect(screen.getByText('Include all')).toBeInTheDocument()
    expect(screen.getByTestId('roll-tag-filter-chip-include-4')).toHaveTextContent('Keep')
    expect(screen.getByTestId('roll-tag-filter-chip-exclude-9')).toHaveTextContent('Drop')

    fireEvent.click(screen.getByTestId('roll-tag-filters-clear'))
    expect(mocks.mutateAsync).toHaveBeenCalledWith({
      include_mode: 'any',
      include_tag_ids: [],
      exclude_tag_ids: [],
    })
  })

  it('saves an ANY/ALL inclusion choice from the editor', () => {
    render(<RollTagFiltersBar />)
    fireEvent.click(screen.getByRole('button', { name: 'Filter by tag' }))
    const keepRow = screen.getByText('Keep').closest('li')
    if (!keepRow) throw new Error('Keep row missing')
    fireEvent.click(within(keepRow).getByRole('button', { name: 'Include' }))
    fireEvent.click(screen.getByRole('radio', { name: 'All tags' }))
    fireEvent.click(screen.getByRole('button', { name: 'Apply filters' }))
    expect(mocks.mutateAsync).toHaveBeenCalledWith({
      include_mode: 'all',
      include_tag_ids: [4],
      exclude_tag_ids: [],
    })
  })

  it('saves an exclusion without requiring an inclusion', () => {
    render(<RollTagFiltersBar />)
    fireEvent.click(screen.getByRole('button', { name: 'Filter by tag' }))
    const dropRow = screen.getByText('Drop').closest('li')
    if (!dropRow) throw new Error('Drop row missing')
    fireEvent.click(within(dropRow).getByRole('button', { name: 'Exclude' }))
    fireEvent.click(screen.getByRole('button', { name: 'Apply filters' }))
    expect(mocks.mutateAsync).toHaveBeenCalledWith({
      include_mode: 'any',
      include_tag_ids: [],
      exclude_tag_ids: [9],
    })
  })
})

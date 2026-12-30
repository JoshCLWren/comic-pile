import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueTagFilter } from '../pages/QueuePage/QueueTagFilter'
import type { Tag } from '../services/api-tags'

const mockUseTags = vi.fn()
vi.mock('../hooks/useTags', () => ({
  useTags: (...args: unknown[]) => mockUseTags(...args),
}))

function tag(id: number, name: string, scope: Tag['scope']): Tag {
  return {
    id,
    name,
    normalized_name: name.toLowerCase(),
    scope,
    owner_user_id: scope === 'private' ? 7 : null,
    color: '#DC2626',
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
  }
}

const physical = tag(11, 'physical', 'private')
const favorites = tag(12, 'favorites', 'private')
const event = tag(13, 'event', 'global')

function catalog(tags: Tag[]) {
  return {
    data: { tags },
    isLoading: false,
    isError: false,
    refetch: vi.fn(),
  }
}

describe('QueueTagFilter (#8277)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    sessionStorage.clear()
    mockUseTags.mockReturnValue(catalog([event, favorites, physical]))
  })

  it('selects several tags with any-match copy and clears them', async () => {
    const user = userEvent.setup()
    const onChange = vi.fn()
    // A Roll saved-filter sentinel: Queue browsing must never touch it.
    sessionStorage.setItem('roll-tag-filters-sentinel', 'unchanged')
    const { rerender } = render(
      <QueueTagFilter selectedTagIds={[]} onSelectedTagIdsChange={onChange} />,
    )

    await user.click(screen.getByRole('button', { name: 'Filter by tag' }))
    expect(screen.getByText('Show series matching any selected tag')).toBeTruthy()
    // The reader's private physical tag is offered ahead of global tags.
    const chips = screen.getAllByRole('button', { name: /^Filter by tag / })
    expect(chips[0].getAttribute('aria-label')).toBe('Filter by tag physical')

    await user.click(screen.getByRole('button', { name: 'Filter by tag physical' }))
    expect(onChange).toHaveBeenLastCalledWith([11])

    rerender(<QueueTagFilter selectedTagIds={[11]} onSelectedTagIdsChange={onChange} />)
    await user.click(screen.getByRole('button', { name: 'Filter by tag favorites' }))
    expect(onChange).toHaveBeenLastCalledWith([11, 12])

    rerender(<QueueTagFilter selectedTagIds={[11, 12]} onSelectedTagIdsChange={onChange} />)
    expect(screen.getByRole('button', { name: 'Remove tag filter physical' })).toBeTruthy()
    await user.click(screen.getByRole('button', { name: 'Clear tag filter' }))
    expect(onChange).toHaveBeenLastCalledWith([])
    expect(sessionStorage.getItem('roll-tag-filters-sentinel')).toBe('unchanged')
  })

  it('shows loading and no-tags states without offering a selection', async () => {
    const user = userEvent.setup()
    mockUseTags.mockReturnValue({
      data: undefined,
      isLoading: true,
      isError: false,
      refetch: vi.fn(),
    })
    const { rerender } = render(
      <QueueTagFilter selectedTagIds={[]} onSelectedTagIdsChange={vi.fn()} />,
    )
    await user.click(screen.getByRole('button', { name: 'Filter by tag' }))
    expect(screen.getByText('Loading tags…')).toBeTruthy()

    mockUseTags.mockReturnValue(catalog([]))
    rerender(<QueueTagFilter selectedTagIds={[]} onSelectedTagIdsChange={vi.fn()} />)
    expect(screen.getByText('No tags yet.')).toBeTruthy()
  })

  it('keeps a restored selection removable even before names load', async () => {
    const user = userEvent.setup()
    const onChange = vi.fn()
    mockUseTags.mockReturnValue({
      data: undefined,
      isLoading: true,
      isError: false,
      refetch: vi.fn(),
    })
    render(<QueueTagFilter selectedTagIds={[11]} onSelectedTagIdsChange={onChange} />)
    await user.click(screen.getByRole('button', { name: 'Remove tag filter Tag 11' }))
    expect(onChange).toHaveBeenLastCalledWith([])
  })
})

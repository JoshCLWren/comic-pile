import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueTagFilter } from '../pages/QueuePage/QueueTagFilter'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import type { Tag } from '../services/api-tags'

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

function seedCatalog(tags: Tag[]) {
  queryClient.setQueryData(queryKeys.tags.list(undefined), { tags })
}

describe('QueueTagFilter (#8277)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    sessionStorage.clear()
    queryClient.clear()
  })

  it('selects several tags with any-match copy and clears them', async () => {
    const user = userEvent.setup()
    const onChange = vi.fn()
    // A Roll saved-filter sentinel: Queue browsing must never touch it.
    sessionStorage.setItem('roll-tag-filters-sentinel', 'unchanged')
    const { rerender } = render(
      <QueueTagFilter selectedTagIds={[]} onSelectedTagIdsChange={onChange} />,
    )
    seedCatalog([event, favorites, physical])

    await user.click(screen.getByRole('button', { name: 'Filter by tag' }))
    expect(screen.getByText('Show series matching any selected tag')).toBeTruthy()
    // Private tags are offered ahead of global tags: physical (private) before
    // event (global); favorites is also private, so its position within the
    // private group follows catalog order.
    const chips = screen.getAllByRole('button', { name: /^Filter by tag / })
    const physicalChip = chips.find((c) => c.getAttribute('aria-label') === 'Filter by tag physical')
    const eventChip = chips.find((c) => c.getAttribute('aria-label') === 'Filter by tag event')
    expect(physicalChip).toBeTruthy()
    expect(eventChip).toBeTruthy()
    expect(chips.indexOf(physicalChip!)).toBeLessThan(chips.indexOf(eventChip!))

    await user.click(physicalChip!)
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
    const { rerender } = render(
      <QueueTagFilter selectedTagIds={[]} onSelectedTagIdsChange={vi.fn()} />,
    )
    await user.click(screen.getByRole('button', { name: 'Filter by tag' }))
    expect(screen.getByText('Loading tags…')).toBeTruthy()

    seedCatalog([])
    rerender(<QueueTagFilter selectedTagIds={[]} onSelectedTagIdsChange={vi.fn()} />)
    expect(screen.getByText('No tags yet.')).toBeTruthy()
  })

  it('keeps a restored selection removable even before names load', async () => {
    const user = userEvent.setup()
    const onChange = vi.fn()
    render(<QueueTagFilter selectedTagIds={[11]} onSelectedTagIdsChange={onChange} />)
    await user.click(screen.getByRole('button', { name: 'Remove tag filter Tag 11' }))
    expect(onChange).toHaveBeenLastCalledWith([])
  })
})

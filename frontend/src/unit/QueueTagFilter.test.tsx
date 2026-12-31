import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueTagFilter } from '../pages/QueuePage/QueueTagFilter'
import { tagsApi } from '../services/api-tags'
import type { Tag, TagListResponse } from '../services/api-tags'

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

function catalogResponse(tags: Tag[]): TagListResponse {
  // SAFETY: TagListResponse's wire shape is { tags }; the array is exactly what
  // the UI reads from the list endpoint, so this object satisfies it.
  return { tags } as TagListResponse
}

describe('QueueTagFilter (#8277)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    sessionStorage.clear()
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('selects several tags with any-match copy and clears them', async () => {
    const user = userEvent.setup()
    const onChange = vi.fn()
    // A Roll saved-filter sentinel: Queue browsing must never touch it.
    sessionStorage.setItem('roll-tag-filters-sentinel', 'unchanged')
    vi.spyOn(tagsApi, 'list').mockResolvedValue(catalogResponse([event, favorites, physical]))
    const { rerender } = render(
      <QueueTagFilter selectedTagIds={[]} onSelectedTagIdsChange={onChange} />,
    )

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

  it('shows the loading state while the catalog loads', async () => {
    const user = userEvent.setup()
    let resolveCatalog: (value: TagListResponse) => void
    const catalogPending = new Promise<TagListResponse>((resolve) => {
      resolveCatalog = resolve
    })
    vi.spyOn(tagsApi, 'list').mockImplementation(() => catalogPending)
    render(<QueueTagFilter selectedTagIds={[]} onSelectedTagIdsChange={vi.fn()} />)

    await user.click(screen.getByRole('button', { name: 'Filter by tag' }))
    expect(screen.getByText('Loading tags…')).toBeTruthy()

    resolveCatalog!({ tags: [] })
    await waitFor(() => expect(screen.getByText('No tags yet.')).toBeTruthy())
  })

  it('keeps a restored selection removable even before names load', async () => {
    const user = userEvent.setup()
    const onChange = vi.fn()
    render(<QueueTagFilter selectedTagIds={[11]} onSelectedTagIdsChange={onChange} />)
    await user.click(screen.getByRole('button', { name: 'Remove tag filter Tag 11' }))
    expect(onChange).toHaveBeenLastCalledWith([])
  })
})

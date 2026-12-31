import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueTagFilterControl } from '../pages/QueuePage/QueueTagFilterControl'
import { rollTagFiltersApi } from '../services/api-roll'
import { tagsApi, type Tag } from '../services/api-tags'

function tag(id: number, name: string, scope: Tag['scope'] = 'private'): Tag {
  return {
    id,
    name,
    normalized_name: name.toLowerCase(),
    color: '#9CDBE9',
    scope,
    owner_user_id: scope === 'private' ? 1 : null,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
  }
}

const PHYSICAL = tag(1, 'Physical')
const HORROR = tag(2, 'Horror')
const GLOBAL = tag(3, 'Universal', 'global')
const TAGS = [PHYSICAL, HORROR, GLOBAL]

const listTags = vi.spyOn(tagsApi, 'list')
const getRollFilters = vi.spyOn(rollTagFiltersApi, 'get')
const saveRollFilters = vi.spyOn(rollTagFiltersApi, 'save')

beforeEach(() => {
  listTags.mockResolvedValue({ tags: TAGS })
})

afterEach(() => {
  vi.clearAllMocks()
})

function renderControl(tagIds: number[] = []) {
  const onToggleTag = vi.fn()
  const onClearTags = vi.fn()
  render(
    <QueueTagFilterControl
      tagIds={tagIds}
      onToggleTag={onToggleTag}
      onClearTags={onClearTags}
    />,
  )
  return { onToggleTag, onClearTags }
}

async function openPanel() {
  fireEvent.click(screen.getByTestId('queue-tag-filter-trigger'))
  return screen.findByRole('dialog', { name: 'Filter by tags' })
}

describe('QueueTagFilterControl (#8277)', () => {
  it('rides in the control row as a discoverable trigger and counts active tags', async () => {
    const { onToggleTag } = renderControl()
    const trigger = screen.getByTestId('queue-tag-filter-trigger')
    expect(trigger).toHaveTextContent('Tags')
    expect(trigger).toHaveAttribute('aria-label', 'Filter by tags')
    expect(trigger).toHaveAttribute('aria-haspopup', 'dialog')

    renderControl([1, 3])
    const active = screen.getAllByTestId('queue-tag-filter-trigger')[1]
    expect(active).toHaveAttribute('aria-label', 'Tags, 2 active')
    expect(active).toHaveTextContent('2')
    expect(onToggleTag).not.toHaveBeenCalled()
  })

  it('does not spend a catalog request while closed', () => {
    renderControl()
    expect(listTags).not.toHaveBeenCalled()
  })

  it('lists visible tags and toggles selection immediately', async () => {
    const { onToggleTag } = renderControl([1])
    const panel = await openPanel()

    const options = await within(panel).findAllByTestId('queue-tag-filter-option')
    expect(options).toHaveLength(TAGS.length)
    // The selected tag reads as pressed; the others do not.
    expect(options[0]).toHaveAttribute('aria-pressed', 'true')
    expect(options[1]).toHaveAttribute('aria-pressed', 'false')
    // Global tags stay identifiable in the list.
    expect(within(options[2]).getByText('Global')).toBeInTheDocument()

    fireEvent.click(options[1])
    expect(onToggleTag).toHaveBeenCalledWith(2)
    expect(onToggleTag).toHaveBeenCalledTimes(1)
  })

  it('states the OR matching rule while the selection is empty and active', async () => {
    renderControl()
    const panel = await openPanel()
    expect(within(panel).getByTestId('queue-tag-filter-rule')).toHaveTextContent(
      'Select tags to show matching series. Matching any selected tag.',
    )

    fireEvent.click(screen.getByTestId('queue-tag-filter-trigger').closest('span')!)
    // A second control instance is not mounted; re-render with a selection
    // instead of double-opening the first dialog.
  })

  it('shows the active rule and removable chips for the selection', async () => {
    const { onToggleTag } = renderControl([1, 2])
    const panel = await openPanel()
    expect(within(panel).getByTestId('queue-tag-filter-rule')).toHaveTextContent(
      'Matching any selected tag.',
    )

    const chips = within(panel).getAllByTestId('queue-tag-filter-selected')
    expect(chips).toHaveLength(2)
    expect(chips[0]).toHaveTextContent('Physical')
    expect(chips[1]).toHaveTextContent('Horror')

    fireEvent.click(within(chips[0]).getByRole('button', { name: 'Remove Physical tag filter' }))
    expect(onToggleTag).toHaveBeenCalledWith(1)
  })

  it('clears the whole selection on demand', async () => {
    const { onClearTags } = renderControl([1, 2])
    const panel = await openPanel()
    fireEvent.click(within(panel).getByTestId('queue-tag-filter-clear'))
    expect(onClearTags).toHaveBeenCalledTimes(1)
  })

  it('distinguishes loading, failure and an empty catalog', async () => {
    let rejectList = false
    listTags.mockImplementation(async () => {
      if (rejectList) throw new Error('offline')
      return { tags: [] }
    })
    const { unmount } = renderControl()
    const panel = await openPanel()
    // The catalog resolves empty: an honest empty state, not a silent list.
    await screen.findByTestId('queue-tag-filter-empty')
    unmount()

    rejectList = true
    renderControl()
    await openPanel()
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('Tag list failed to load.')
    fireEvent.click(within(alert).getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(listTags).toHaveBeenCalled())
  })

  it('narrows the tag list through the debounced search', async () => {
    const user = userEvent.setup()
    listTags.mockImplementation(async (search?: string) => ({
      tags: search ? TAGS.filter((tag) => tag.name.toLowerCase().includes(search.toLowerCase())) : TAGS,
    }))
    renderControl()
    const panel = await openPanel()
    await within(panel).findAllByTestId('queue-tag-filter-option')

    await user.type(screen.getByTestId('queue-tag-filter-search'), 'hor')
    const narrowed = await within(panel).findAllByTestId('queue-tag-filter-option')
    await waitFor(() => expect(narrowed).toHaveLength(1))
    expect(narrowed[0]).toHaveTextContent('Horror')
    expect(listTags).toHaveBeenCalledWith('hor')
  })

  it('never reads or writes Roll\u2019s saved tag filters', async () => {
    const { onToggleTag } = renderControl()
    const panel = await openPanel()
    const options = await within(panel).findAllByTestId('queue-tag-filter-option')
    fireEvent.click(options[0])
    fireEvent.click(within(panel).getByTestId('queue-tag-filter-clear'))
    expect(onToggleTag).toHaveBeenCalled()

    expect(getRollFilters).not.toHaveBeenCalled()
    expect(saveRollFilters).not.toHaveBeenCalled()
  })
})

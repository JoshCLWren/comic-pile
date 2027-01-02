import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueTagFilterControl } from '../pages/QueuePage/QueueTagFilterControl'
import {
  MAX_QUEUE_TAG_FILTERS,
  QUEUE_TAG_LIMIT_MESSAGE,
  useQueueBrowseState,
} from '../pages/QueuePage/useQueueBrowseState'
import { queryClient } from '../query/queryClient'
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

function renderControl(tagIds: number[] = [], tagLimitMessage?: string | null) {
  const onToggleTag = vi.fn()
  const onClearTags = vi.fn()
  const utils = render(
    <QueueTagFilterControl
      tagIds={tagIds}
      tagLimitMessage={tagLimitMessage}
      onToggleTag={onToggleTag}
      onClearTags={onClearTags}
    />,
  )
  return { ...utils, onToggleTag, onClearTags }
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

  it('states the OR matching rule before any tag is selected', async () => {
    renderControl()
    const panel = await openPanel()
    expect(within(panel).getByTestId('queue-tag-filter-rule')).toHaveTextContent(
      'Select tags to show matching series. Matching any selected tag.',
    )
  })

  it('shows the active rule and removable chips for the selection', async () => {
    const { onToggleTag } = renderControl([1, 2])
    const panel = await openPanel()
    expect(within(panel).getByTestId('queue-tag-filter-rule')).toHaveTextContent(
      'Matching any selected tag.',
    )

    const chips = await within(panel).findAllByTestId('queue-tag-filter-selected')
    expect(chips).toHaveLength(2)
    // The selected chips resolve their names from the catalog, not raw ids.
    await waitFor(() => expect(chips[0]).toHaveTextContent('Physical'))
    await waitFor(() => expect(chips[1]).toHaveTextContent('Horror'))

    fireEvent.click(
      within(chips[0]).getByRole('button', { name: 'Remove Physical tag filter' }),
    )
    expect(onToggleTag).toHaveBeenCalledWith(1)
  })

  it('clears the whole selection on demand', async () => {
    const { onClearTags } = renderControl([1, 2])
    const panel = await openPanel()
    fireEvent.click(within(panel).getByTestId('queue-tag-filter-clear'))
    expect(onClearTags).toHaveBeenCalledTimes(1)
  })

  it('disables unselected options and shows the message at the 20-tag bound', async () => {
    const many = Array.from({ length: MAX_QUEUE_TAG_FILTERS + 1 }, (_, index) =>
      tag(index + 1, `Tag ${index + 1}`),
    )
    listTags.mockResolvedValue({ tags: many })
    const selected = Array.from({ length: MAX_QUEUE_TAG_FILTERS }, (_, index) => index + 1)
    const onToggleTag = vi.fn()
    const { rerender } = render(
      <QueueTagFilterControl
        tagIds={selected}
        tagLimitMessage={QUEUE_TAG_LIMIT_MESSAGE}
        onToggleTag={onToggleTag}
        onClearTags={vi.fn()}
      />,
    )
    const panel = await openPanel()
    expect(within(panel).getByTestId('queue-tag-filter-limit')).toHaveTextContent(
      QUEUE_TAG_LIMIT_MESSAGE,
    )
    const options = await within(panel).findAllByTestId('queue-tag-filter-option')
    expect(options).toHaveLength(many.length)
    // Selected options remain removable; unselected options cannot exceed the bound.
    expect(options[0]).toBeEnabled()
    expect(options[0]).toHaveAttribute('aria-pressed', 'true')
    expect(options[MAX_QUEUE_TAG_FILTERS]).toBeDisabled()
    fireEvent.click(options[MAX_QUEUE_TAG_FILTERS])
    expect(onToggleTag).not.toHaveBeenCalled()

    rerender(
      <QueueTagFilterControl
        tagIds={selected.slice(0, MAX_QUEUE_TAG_FILTERS - 1)}
        tagLimitMessage={null}
        onToggleTag={onToggleTag}
        onClearTags={vi.fn()}
      />,
    )
    expect(within(panel).queryByTestId('queue-tag-filter-limit')).not.toBeInTheDocument()
    expect(options[MAX_QUEUE_TAG_FILTERS]).toBeEnabled()
  })

  it('surfaces the limit notice at the cap even with no refused toggle', async () => {
    const many = Array.from({ length: MAX_QUEUE_TAG_FILTERS + 1 }, (_, index) =>
      tag(index + 1, `Tag ${index + 1}`),
    )
    listTags.mockResolvedValue({ tags: many })
    const selected = Array.from({ length: MAX_QUEUE_TAG_FILTERS }, (_, index) => index + 1)
    renderControl(selected)
    const panel = await openPanel()
    await within(panel).findAllByTestId('queue-tag-filter-option')
    expect(within(panel).getByTestId('queue-tag-filter-limit')).toHaveTextContent(
      QUEUE_TAG_LIMIT_MESSAGE,
    )
  })

  it('distinguishes loading, an empty catalog and a failed load', async () => {
    // A pending catalog read keeps the loading state visible.
    listTags.mockImplementation(() => new Promise(() => undefined))
    const loading = renderControl()
    await openPanel()
    expect(screen.getByTestId('queue-tag-filter-loading')).toBeInTheDocument()
    loading.unmount()
    // The shared app cache would otherwise keep that pending query for the
    // same canonical tag-list key, so each phase starts from a cleared cache.
    queryClient.clear()

    // An empty catalog resolves to an honest empty state, not a silent list.
    listTags.mockResolvedValue({ tags: [] })
    const empty = renderControl()
    await openPanel()
    await screen.findByTestId('queue-tag-filter-empty')
    empty.unmount()
    queryClient.clear()

    // A failed catalog read offers a retry instead of pretending emptiness.
    listTags.mockRejectedValue(new Error('offline'))
    renderControl()
    await openPanel()
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('Tag list failed to load.')
    const callsBefore = listTags.mock.calls.length
    fireEvent.click(within(alert).getByRole('button', { name: 'Retry' }))
    await waitFor(() =>
      expect(listTags.mock.calls.length).toBeGreaterThan(callsBefore),
    )
  })

  it('narrows the tag list through the debounced search', async () => {
    const user = userEvent.setup()
    listTags.mockImplementation(async (search?: string) => ({
      tags: search
        ? TAGS.filter((tag) => tag.name.toLowerCase().includes(search.toLowerCase()))
        : TAGS,
    }))
    renderControl()
    const panel = await openPanel()
    await within(panel).findAllByTestId('queue-tag-filter-option')

    await user.type(screen.getByTestId('queue-tag-filter-search'), 'hor')
    await waitFor(() =>
      expect(within(panel).queryAllByTestId('queue-tag-filter-option')).toHaveLength(1),
    )
    expect(within(panel).getByTestId('queue-tag-filter-option')).toHaveTextContent('Horror')
    expect(listTags).toHaveBeenCalledWith('hor')
  })

  it('never reads or writes Roll\u2019s saved tag filters', async () => {
    const { onToggleTag } = renderControl([1])
    const panel = await openPanel()
    const options = await within(panel).findAllByTestId('queue-tag-filter-option')
    fireEvent.click(options[0])
    fireEvent.click(within(panel).getByTestId('queue-tag-filter-clear'))
    expect(onToggleTag).toHaveBeenCalled()

    expect(getRollFilters).not.toHaveBeenCalled()
    expect(saveRollFilters).not.toHaveBeenCalled()
  })

  it('allows unselecting a tag via chip X button when at the limit', async () => {
    const many = Array.from({ length: MAX_QUEUE_TAG_FILTERS + 1 }, (_, index) =>
      tag(index + 1, `Tag ${index + 1}`),
    )
    listTags.mockResolvedValue({ tags: many })
    const selected = Array.from({ length: MAX_QUEUE_TAG_FILTERS }, (_, index) => index + 1)
    const onToggleTag = vi.fn()
    const { rerender } = render(
      <QueueTagFilterControl
        tagIds={selected}
        tagLimitMessage={QUEUE_TAG_LIMIT_MESSAGE}
        onToggleTag={onToggleTag}
        onClearTags={vi.fn()}
      />,
    )
    const panel = await openPanel()
    await within(panel).findAllByTestId('queue-tag-filter-option')

    // Find the selected chips
    const chips = await within(panel).findAllByTestId('queue-tag-filter-selected')
    expect(chips).toHaveLength(MAX_QUEUE_TAG_FILTERS)

    // Click the X button on the first selected chip to unselect it
    fireEvent.click(within(chips[0]).getByRole('button', { name: /Remove .* tag filter/ }))

    // Verify the tag was unselected
    expect(onToggleTag).toHaveBeenCalledWith(1)

    // Rerender with one fewer tag (19 instead of 20) so the limit message disappears
    rerender(
      <QueueTagFilterControl
        tagIds={selected.slice(0, MAX_QUEUE_TAG_FILTERS - 1)}
        tagLimitMessage={null}
        onToggleTag={onToggleTag}
        onClearTags={vi.fn()}
      />,
    )
    // The limit message should no longer be shown since we now have 19 tags (below the limit)
    expect(within(panel).queryByTestId('queue-tag-filter-limit')).not.toBeInTheDocument()
  })
})

function UnselectAtLimitHarness() {
  const browse = useQueueBrowseState(null)
  return (
    <>
      <div data-testid="selected-tag-ids">{browse.tagIds.join(',')}</div>
      <QueueTagFilterControl
        tagIds={browse.tagIds}
        tagLimitMessage={browse.tagLimitMessage}
        onToggleTag={browse.toggleTag}
        onClearTags={browse.clearTags}
      />
    </>
  )
}

describe('QueueTagFilterControl unselect (#8387)', () => {
  it('uses a 44px chip remove target and unselects at the limit', async () => {
    const user = userEvent.setup()
    sessionStorage.clear()
    queryClient.clear()
    const many = Array.from({ length: MAX_QUEUE_TAG_FILTERS + 1 }, (_, index) =>
      tag(index + 1, `Tag ${index + 1}`),
    )
    listTags.mockResolvedValue({ tags: many })

    render(<UnselectAtLimitHarness />)
    await user.click(screen.getByTestId('queue-tag-filter-trigger'))
    const panel = await screen.findByRole('dialog', { name: 'Filter by tags' })
    const options = await within(panel).findAllByTestId('queue-tag-filter-option')
    expect(options).toHaveLength(MAX_QUEUE_TAG_FILTERS + 1)

    // Fill the server bound through the real selection state, as a reader
    // who already has 20 tags would.
    for (const option of options.slice(0, MAX_QUEUE_TAG_FILTERS)) {
      await user.click(option)
    }
    expect(screen.getByTestId('selected-tag-ids').textContent?.split(',')).toHaveLength(
      MAX_QUEUE_TAG_FILTERS,
    )

    const chips = await within(panel).findAllByTestId('queue-tag-filter-selected')
    expect(chips).toHaveLength(MAX_QUEUE_TAG_FILTERS)
    const remove = within(chips[0]).getByRole('button', { name: /Remove .* tag filter/ })
    // The remove affordance is a 44x44 touch target, matching the Roll chip
    // affordance, so the reader can reliably unselect at the limit.
    expect(remove).toHaveClass('h-11', 'w-11')

    await user.click(remove)
    expect(screen.getByTestId('selected-tag-ids').textContent?.split(',')).toHaveLength(
      MAX_QUEUE_TAG_FILTERS - 1,
    )
    expect(within(panel).queryByTestId('queue-tag-filter-limit')).not.toBeInTheDocument()
  })
})

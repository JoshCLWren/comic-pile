import { render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { QueueTagFilterControl } from '../pages/QueuePage/QueueTagFilterControl'
import { MAX_QUEUE_TAG_FILTERS, useQueueBrowseState } from '../pages/QueuePage/useQueueBrowseState'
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

const many = Array.from({ length: MAX_QUEUE_TAG_FILTERS + 1 }, (_, i) => tag(i + 1, `Tag ${i + 1}`))
vi.spyOn(tagsApi, 'list').mockResolvedValue({ tags: many })

function Harness() {
  const browse = useQueueBrowseState(null)
  return (
    <>
      <div data-testid="ids">{browse.tagIds.join(',')}</div>
      <QueueTagFilterControl
        tagIds={browse.tagIds}
        tagLimitMessage={browse.tagLimitMessage}
        onToggleTag={browse.toggleTag}
        onClearTags={browse.clearTags}
      />
    </>
  )
}

describe('scratch integration', () => {
  it('removes via chip X at the limit with a real pointer and rerenders', async () => {
    const user = userEvent.setup()
    render(<Harness />)
    await user.click(screen.getByTestId('queue-tag-filter-trigger'))
    const panel = await screen.findByRole('dialog', { name: 'Filter by tags' })
    const options = await within(panel).findAllByTestId('queue-tag-filter-option')
    expect(options).toHaveLength(MAX_QUEUE_TAG_FILTERS + 1)
    for (const option of options.slice(0, MAX_QUEUE_TAG_FILTERS)) {
      await user.click(option)
    }
    expect(screen.getByTestId('ids').textContent?.split(',')).toHaveLength(MAX_QUEUE_TAG_FILTERS)

    const chips = await within(panel).findAllByTestId('queue-tag-filter-selected')
    expect(chips).toHaveLength(MAX_QUEUE_TAG_FILTERS)
    const remove = within(chips[0]).getByRole('button', { name: /Remove .* tag filter/ })
    await user.click(remove)
    expect(screen.getByTestId('ids').textContent?.split(',')).toHaveLength(MAX_QUEUE_TAG_FILTERS - 1)
    expect(screen.getByTestId('ids').textContent).not.toContain('1')
    expect(within(panel).queryByTestId('queue-tag-filter-limit')).not.toBeInTheDocument()
  })
})
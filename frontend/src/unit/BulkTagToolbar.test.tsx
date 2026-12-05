import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { BulkTagToolbar } from '../components/Tags/BulkTagToolbar'
import { tagsApi, type Tag } from '../services/api-tags'

vi.mock('../services/api-tags', async (importOriginal) => {
  // SAFETY: the palette constants and payload types are real; only the transport singleton is doubled.
  const actual = await importOriginal<typeof import('../services/api-tags')>()
  return {
    ...actual,
    tagsApi: {
      list: vi.fn(),
      get: vi.fn(),
      create: vi.fn(),
      update: vi.fn(),
      delete: vi.fn(),
      usage: vi.fn(),
      assign: vi.fn(),
      unassign: vi.fn(),
      bulkAssign: vi.fn(),
      bulkUnassign: vi.fn(),
      effectiveForIssue: vi.fn(),
      effectiveForThread: vi.fn(),
      effectiveForPlan: vi.fn(),
      threadIssuesEffective: vi.fn(),
    },
  }
})

const mockedTagsApi = vi.mocked(tagsApi)

const bulkTag: Tag = {
  id: 1,
  name: 'Private 1',
  normalized_name: 'private 1',
  scope: 'private',
  owner_user_id: 1,
  color: '#DC2626',
  created_at: '',
  updated_at: '',
}

const bulkSuccess = {
  tag_id: 1,
  target_type: 'Issue' as const,
  requested_ids: [1, 2],
  affected_ids: [1, 2],
  already_ids: [],
  still_inherited_ids: [],
}

beforeEach(() => {
  vi.mocked(tagsApi.list).mockReset().mockResolvedValue({ tags: [bulkTag] })
  vi.mocked(tagsApi.bulkAssign).mockReset()
  vi.mocked(tagsApi.bulkUnassign).mockReset()
})

function renderToolbar(onClearSelection: () => void, onDone?: (summary: string) => void) {
  return render(
    <MemoryRouter>
      <BulkTagToolbar
        selectedIds={[1, 2]}
        onClearSelection={onClearSelection}
        onDone={onDone}
      />
    </MemoryRouter>,
  )
}

describe('BulkTagToolbar selection lifecycle (issue #3709)', () => {
  it('keeps a failed selection armed and only clears it after the retry succeeds', async () => {
    const user = userEvent.setup()
    const onClearSelection = vi.fn()
    const onDone = vi.fn()
    mockedTagsApi.bulkAssign
      .mockRejectedValueOnce({ response: { data: { detail: 'Tag is managed by an admin' } } })
      .mockResolvedValueOnce(bulkSuccess)

    renderToolbar(onClearSelection, onDone)
    await user.click(await screen.findByRole('button', { name: /Private 1/ }))
    await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('Tag is managed by an admin')
    expect(onClearSelection).not.toHaveBeenCalled()
    expect(onDone).not.toHaveBeenCalled()
    // The picked tag stays armed so the same selection can be retried.
    expect(screen.getByRole('button', { name: 'Add tag to 2' })).toBeEnabled()
    expect(screen.getByText('2 selected')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))

    await waitFor(() => expect(onClearSelection).toHaveBeenCalledTimes(1))
    expect(onDone).toHaveBeenCalledWith(
      'Tagged “Private 1” on 2 of 2 selected issues.',
    )
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })
})

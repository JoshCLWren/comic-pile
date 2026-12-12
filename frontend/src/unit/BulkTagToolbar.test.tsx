import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { BulkTagToolbar } from '../components/Tags/BulkTagToolbar'
import api from '../services/api'
import type { Tag } from '../services/api-tags'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const ASSIGN = 'POST /api/v2/tags/1/assignment-batches'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let assignAnswers: LedgerResponse[]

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
  assignAnswers = []
  ledger = installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/tags': () => ({ data: { tags: [bulkTag] } }),
      [ASSIGN]: () => assignAnswers.shift(),
    },
  })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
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
    assignAnswers = [
      { status: 403, data: { detail: 'Tag is managed by an admin' } },
      { data: bulkSuccess },
    ]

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
    const assigns = ledger.requests().filter(request => `${request.method} ${request.path}` === ASSIGN)
    expect(assigns).toHaveLength(2)
    expect(ledger.unhandled().filter(key => key !== 'GET /api/v2/auth/csrf')).toEqual([])
  })
})

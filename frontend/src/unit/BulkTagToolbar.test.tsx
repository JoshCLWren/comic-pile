import { cleanup, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { BulkTagToolbar } from '../components/Tags/BulkTagToolbar'
import type { Tag } from '../services/api-tags'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

type BulkResponder = (id: number, body: unknown) => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let listResponder: () => LedgerResponse
let bulkAssignResponder: BulkResponder
let bulkUnassignResponder: BulkResponder

function bulkAssignCalls() { return transport.calls('POST /api/v2/tags/1/assignment-batches') }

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
  listResponder = () => ({ data: { tags: [bulkTag] } })
  bulkAssignResponder = () => ({ data: bulkSuccess })
  bulkUnassignResponder = () => ({ data: bulkSuccess })
  const handlers: HandlerMap = {
    'GET /api/v2/tags': () => listResponder(),
    'POST /api/v2/tags/1/assignment-batches': (request) => bulkAssignResponder(1, jsonBody(request)),
    'POST /api/v2/tags/1/unassignment-batches': (request) => bulkUnassignResponder(1, jsonBody(request)),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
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
    let attempts = 0
    bulkAssignResponder = () => {
      attempts += 1
      if (attempts === 1) return { status: 409, data: { detail: 'Tag is managed by an admin' } }
      return { data: bulkSuccess }
    }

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
    expect(bulkAssignCalls()).toHaveLength(2)
    expect(jsonBody(bulkAssignCalls()[0]!)).toEqual({ target_type: 'Issue', target_ids: [1, 2] })
    expect(onDone).toHaveBeenCalledWith(
      'Tagged “Private 1” on 2 of 2 selected issues.',
    )
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })
})

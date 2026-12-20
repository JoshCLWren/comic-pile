import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import QueueBulkReadOperations from '../pages/QueuePage/QueueBulkReadOperations'
import { writeBulkReadReceipt } from '../hooks/useBulkReadOperations'
import type {
  IssueReadOperationItem,
  IssueReadOperationResponse,
  IssueReadOperationUndoResponse,
} from '../services/api-issues'
import api from '../services/api'
import { queryClient } from '../query/queryClient'
import { installNetworkLedger, type HandlerMap, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

function item(issueId: number): IssueReadOperationItem {
  return { issue_id: issueId, thread_id: 42, issue_number: String(issueId), previous_status: 'unread' }
}

function operation(id: number, items: IssueReadOperationItem[]): IssueReadOperationResponse {
  return { id, operation_type: 'bulk_mark_read', created_at: '2026-12-12T12:00:00Z', undone_at: null, items }
}

/** Seed the browser receipts and answer each operation read and its undo. */
function serveOperations(operations: IssueReadOperationResponse[]) {
  const handlers: HandlerMap = {}
  for (const entry of operations) {
    writeBulkReadReceipt(42, entry.id)
    handlers[`GET /api/v2/issue-read-operations/${entry.id}`] = () => ({ data: entry })
    const undone: IssueReadOperationUndoResponse = {
      operation: { ...entry, undone_at: '2026-12-12T12:05:00Z' },
      undone_issue_ids: entry.items.map(entryItem => entryItem.issue_id),
      skipped_issue_ids: [],
    }
    handlers[`POST /api/v2/issue-read-operations/${entry.id}/undo`] = () => ({ data: undone })
  }
  ledger = installNetworkLedger(api, { handlers })
}

/** The undo writes that reached the server, in order. */
function undoRequests(): string[] {
  return ledger
    .requests()
    .filter(request => request.method === 'POST' && request.path.endsWith('/undo'))
    .map(request => request.path)
}

describe('QueueBulkReadOperations', () => {
  beforeEach(() => {
    localStorage.clear()
    queryClient.clear()
  })

  afterEach(() => {
    expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
    localStorage.clear()
    queryClient.clear()
  })

  it('renders nothing when there is no operation and no message', () => {
    serveOperations([])
    const { container } = render(<QueueBulkReadOperations />)
    expect(container).toBeEmptyDOMElement()
    expect(ledger.requests()).toEqual([])
  })

  it('renders a persisted reviewable operation and its undo message', async () => {
    serveOperations([operation(7, []), operation(9, [item(1)])])

    render(<QueueBulkReadOperations />)

    const row = (await screen.findByText(/Operation #9 · 1 issue · series 42/)).closest('li')
    if (!row) throw new Error('operation #9 renders outside its list row')
    fireEvent.click(within(row).getByRole('button', { name: 'Undo' }))

    expect(await screen.findByRole('status')).toHaveTextContent('Bulk read undone.')
    expect(screen.getByTestId('bulk-read-operations')).toBeInTheDocument()
    expect(screen.getByText('Reviewable bulk reads')).toBeInTheDocument()
    expect(screen.getByText(/Operation #7 · 0 issues · series 42/)).toBeInTheDocument()
    expect(screen.queryByText(/Operation #9/)).not.toBeInTheDocument()
  })

  it('uses the singular label for a single issue and undoes the exact operation', async () => {
    serveOperations([operation(8, [item(1)])])

    render(<QueueBulkReadOperations />)

    expect(await screen.findByText(/Operation #8 · 1 issue · series 42/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Undo' }))
    await waitFor(() => expect(undoRequests()).toEqual(['/api/v2/issue-read-operations/8/undo']))
  })
})

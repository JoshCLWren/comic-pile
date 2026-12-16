import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import HistoryPage from '../pages/HistoryPage'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryClient } from '../query/queryClient'
import { writeBulkReadReceipt } from '../hooks/useBulkReadOperations'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { ActivityItem } from '../services/api-activity'
import type { IssueReadOperationResponse } from '../services/api-issues'

let transport: ReadingListTransport
let restorePages: Array<{ issues: Array<{ id: number }>; nextPageToken: string | null }>
let failListOnce: boolean

const activityItem: ActivityItem = {
  event_id: 9001,
  type: 'roll',
  timestamp: '2026-11-08T15:42:35.028000Z',
  die_before: 6,
  die_after: null,
  rating: null,
  issue_id: 1121330,
  thread_id: 3153,
  thread_title: 'Saga',
  issue_number: '4',
  session_id: null,
}

const OPERATION: IssueReadOperationResponse = {
  id: 7,
  operation_type: 'bulk_mark_read',
  created_at: '2026-11-08T15:42:35.028000Z',
  undone_at: null,
  items: [
    { issue_id: 21, thread_id: 42, issue_number: '1', previous_status: 'unread' },
    { issue_id: 22, thread_id: 42, issue_number: '2', previous_status: 'unread' },
  ],
}

function activityGets() {
  return transport.ledger.requests().filter((r) => r.method === 'GET' && r.path === '/api/v2/activity')
}

beforeEach(() => {
  queryClient.clear()
  localStorage.clear()
  restorePages = [{ issues: [], nextPageToken: null }]
  failListOnce = false
  const handlers: HandlerMap = {
    'GET /api/v2/activity': () => ({ data: { items: [activityItem], next_page_token: null } }),
    'GET /api/v2/issue-read-operations/7': () => ({ data: OPERATION }),
    'POST /api/v2/issue-read-operations/7/undo': () => ({
      data: { operation: { ...OPERATION, undone_at: '2026-11-08T16:00:00Z' }, undone_issue_ids: [21, 22], skipped_issue_ids: [] },
    }),
    'GET /api/v2/threads/3153/issues': (request) => {
      if (failListOnce) {
        failListOnce = false
        return { status: 500, data: { detail: 'offline' } }
      }
      const token = request.query.page_token?.[0]
      const page = token === undefined
        ? restorePages[0]
        : restorePages.find((_, index) => restorePages[index - 1]?.nextPageToken === token) ?? restorePages.at(-1)
      return { data: { issues: page?.issues ?? [], next_page_token: page?.nextPageToken ?? null } }
    },
    'POST /api/v2/issue-read-marker-removals': () => ({ data: { id: 3 } }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

function renderHistory() {
  return render(
    <QueryClientProvider client={queryClient}>
      <ToastProvider>
        <MemoryRouter>
          <HistoryPage />
        </MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>,
  )
}

describe('HistoryPage bulk read undo and restore', () => {
  it('offers undo for a persisted operation and shows its result message', async () => {
    writeBulkReadReceipt(42, 7)
    renderHistory()

    const section = await screen.findByTestId('bulk-read-operations')
    expect(section).toHaveTextContent('Operation #7 · 2 issues · series 42')
    fireEvent.click(screen.getByRole('button', { name: 'Undo' }))
    expect(await screen.findByRole('status')).toHaveTextContent('Bulk read undone.')
    expect(transport.calls('POST /api/v2/issue-read-operations/7/undo')).toHaveLength(1)
    await waitFor(() => expect(screen.queryByTestId('bulk-read-operations')).not.toBeInTheDocument())
  })

  it('restores read issues and reports the completed restore', async () => {
    restorePages = [{ issues: [{ id: 900 }], nextPageToken: null }]
    renderHistory()
    await waitFor(() => expect(activityGets().length).toBeGreaterThan(0))
    const activityBefore = activityGets().length
    fireEvent.click(await screen.findByRole('button', { name: 'Restore unread' }))

    await waitFor(() => expect(transport.calls('POST /api/v2/issue-read-marker-removals')).toHaveLength(1))
    expect(jsonBody<{ issue_ids: number[] }>(transport.calls('POST /api/v2/issue-read-marker-removals')[0]!).issue_ids).toEqual([900])
    expect(await screen.findByText('Restored read issues to unread.')).toBeInTheDocument()
    await waitFor(() => expect(activityGets().length).toBeGreaterThan(activityBefore))
    const listCalls = transport.ledger.requests().filter((r) => r.method === 'GET' && r.path === '/api/v2/threads/3153/issues')
    expect(listCalls[0]!.query.status?.[0]).toBe('read')
    expect(listCalls[0]!.query.page_size?.[0]).toBe('100')
  })

  it('reports an empty restore without writing', async () => {
    restorePages = [{ issues: [], nextPageToken: null }]
    renderHistory()
    fireEvent.click(await screen.findByRole('button', { name: 'Restore unread' }))

    expect(await screen.findByText('No read issues to restore.')).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/issue-read-marker-removals')).toEqual([])
  })

  it('reports a failed restore without hiding the failure', async () => {
    failListOnce = true
    renderHistory()
    await waitFor(() => expect(activityGets().length).toBeGreaterThan(0))
    const activityBefore = activityGets().length
    fireEvent.click(await screen.findByRole('button', { name: 'Restore unread' }))

    expect(await screen.findByText('Failed to restore unread issues.')).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/issue-read-marker-removals')).toEqual([])
    expect(activityGets().length).toBe(activityBefore)
  })
})

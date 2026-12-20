import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryKeys } from '../query/queryKeys'
import { queryClient } from '../query/queryClient'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

beforeEach(() => {
  queryClient.clear()
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': () => ({
      data: {
        id: 1, title: 'Saga', issues_remaining: 5, queue_position: 1,
        status: 'active', total_issues: 10, next_unread_issue_number: '1', notes: null,
      },
    }),
    'PATCH /api/v2/threads/1': () => ({ data: {} }),
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [{ id: 1, thread_id: 1, issue_number: '6', status: 'unread', read_at: null, created_at: 'now' }],
        next_page_token: null,
        total_count: 1,
        page_size: 100,
      },
    }),
    'GET /api/v2/threads/1/creatorCredits': () => ({ data: { issues: [], next_page_token: null } }),
    'GET /api/v2/threads/1/connections': () => ({ data: { connected_threads: [] } }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/threads': () => ({ data: { threads: [], next_page_token: null } }),
    'GET /api/v2/issues/1/dependencies': () => ({ data: { incoming: [], outgoing: [] } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/threads/1': () => ({
      data: { target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/1/issues': () => ({ data: { thread_id: 1, issues: [] } }),
    'GET /api/v2/tags/effective/issues/1': () => ({
      data: { target_type: 'Issue', target_id: 1, direct_tags: [], effective_tags: [] },
    }),
    'POST /api/v2/reading-boundaries': () => ({
      data: {
        evaluator: 'enabled',
        threads: { 1: { thread_id: 1, state: 'available', summary: 'Available now', blockers: [] } },
      },
    }),
    'POST /api/v2/threads:explainEligibility': () => ({
      data: { threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } },
    }),
    'POST /api/v2/issues/1/read-markers': () => ({ data: {} }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

function renderPage() {
  return render(
    <MemoryRouter initialEntries={['/thread/1']}>
      <ToastProvider>
        <Routes>
          <Route path="/thread/:id" element={<ThreadDetailView />} />
        </Routes>
      </ToastProvider>
    </MemoryRouter>,
  )
}

it('reconciles canonical reader projections after issue mutations in the edit modal (#5537)', async () => {
  const invalidateQueries = vi.spyOn(queryClient, 'invalidateQueries')
  const user = userEvent.setup()
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await screen.findByLabelText('Notes')
  // Deferred toggle: queued in the draft, flushed by Save through the real
  // IssueToggleList, which then reconciles reader projections.
  await user.click(await screen.findByRole('button', { name: 'Toggle issue #6' }))
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))

  await waitFor(() => {
    expect(transport.calls('POST /api/v2/issues/1/read-markers')).toHaveLength(1)
  })
  await waitFor(() => {
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: queryKeys.thread.issuePages(1),
    })
  })
  expect(invalidateQueries).toHaveBeenCalledWith({
    queryKey: queryKeys.thread.detail(1),
    exact: true,
  })
})

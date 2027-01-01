import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, expect, it } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

beforeEach(() => {
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': () => ({
      data: {
        id: 1, title: 'X-men unlimited', issues_remaining: 1, queue_position: 1,
        status: 'active', total_issues: 3, next_unread_issue_number: '45', notes: null,
      },
    }),
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [
          { id: 21, thread_id: 1, issue_number: '21', status: 'read', read_at: 'now', created_at: 'now' },
          { id: 45, thread_id: 1, issue_number: '45', status: 'unread', read_at: null, created_at: 'now' },
        ],
        next_page_token: null,
        total_count: 2,
        page_size: 100,
      },
    }),
    'GET /api/v2/threads/1/creatorCredits': () => ({ data: { issues: [], next_page_token: null } }),
    'GET /api/v2/threads/1/connections': () => ({ data: { connected_threads: [] } }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/threads': () => ({ data: { threads: [], next_page_token: null } }),
    'GET /api/v2/issues/21/dependencies': () => ({ data: { incoming: [], outgoing: [] } }),
    'GET /api/v2/issues/45/dependencies': () => ({ data: { incoming: [], outgoing: [] } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/threads/1': () => ({
      data: { target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/1/issues': () => ({ data: { thread_id: 1, issues: [] } }),
    'GET /api/v2/tags/effective/issues/21': () => ({
      data: { target_type: 'Issue', target_id: 21, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/issues/45': () => ({
      data: { target_type: 'Issue', target_id: 45, direct_tags: [], effective_tags: [] },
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
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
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

it('keeps the collapsed Issues count aligned with the expanded list when the stored total is stale', async () => {
  // #6587: a suppressed/merged row can leave threads.total_issues at 3 while
  // the actual expanded list has two visible issues. Once the list is loaded,
  // the header must use the same count as the list and keep it after collapse.
  renderPage()
  await waitFor(() => expect(screen.getByText('X-men unlimited')).toBeInTheDocument())
  expect(screen.getByText('Issues (3)')).toBeInTheDocument()

  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #21 in X-men unlimited' })).toBeInTheDocument())
  expect(screen.getByText('Issues (2)')).toBeInTheDocument()
  expect(transport.calls('GET /api/v2/threads/1/issues')).toHaveLength(1)

  await user.click(screen.getByRole('button', { name: 'Collapse' }))
  expect(screen.getByText('Issues (2)')).toBeInTheDocument()
})

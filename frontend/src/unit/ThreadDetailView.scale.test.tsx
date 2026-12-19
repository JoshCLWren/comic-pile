import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, expect, it } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

interface ServedThread {
  id: number
  title: string
  issues_remaining: number
  queue_position: number
  status: string
  total_issues: number | null
  next_unread_issue_number?: string
  notes: string | null
}

let transport: ReadingListTransport
let servedThread: ServedThread

function renderThreadDetail() {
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

beforeEach(() => {
  servedThread = {
    id: 1,
    title: 'Scale Test',
    issues_remaining: 0,
    queue_position: 1,
    status: 'active',
    total_issues: 0,
    next_unread_issue_number: '2',
    notes: null,
  }
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': () => ({ data: servedThread }),
    'GET /api/v2/threads/1/issues': () => ({ data: { issues: [], next_page_token: null, total_count: 0, page_size: 100 } }),
    'GET /api/v2/threads/1/creatorCredits': () => ({ data: { issues: [], next_page_token: null } }),
    'GET /api/v2/threads/1/connections': () => ({ data: { connected_threads: [] } }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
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
    'POST /api/v2/threads:explainEligibility': () => ({ data: { threads: {} } }),
    'POST /api/v2/reading-boundaries': () => ({ data: { threads: {}, evaluator: 'unavailable' } }),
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

it.each([25, 250, 1_000, 10_000])(
  'renders metadata for a %,d-issue thread without requesting issue rows',
  async (totalIssues) => {
    servedThread = {
      id: 1,
      title: `Scale Test ${totalIssues}`,
      issues_remaining: totalIssues - 1,
      queue_position: 1,
      status: 'active',
      total_issues: totalIssues,
      next_unread_issue_number: '2',
      notes: null,
    }

    renderThreadDetail()

    await waitFor(() => {
      expect(screen.getByText(`Scale Test ${totalIssues}`)).toBeInTheDocument()
    })

    expect(screen.getByText(`Issues (${totalIssues})`)).toBeInTheDocument()
    expect(screen.getByText('Next up: #2')).toBeInTheDocument()
    expect(transport.calls('GET /api/v2/threads/1/issues')).toEqual([])
  },
)

it('keeps unmigrated threads independent from the issue-list endpoint', async () => {
  servedThread = {
    id: 1,
    title: 'Legacy Thread',
    issues_remaining: 12,
    queue_position: 3,
    status: 'active',
    total_issues: null,
    notes: null,
  }

  renderThreadDetail()

  await waitFor(() => {
    expect(screen.getByText('Legacy Thread')).toBeInTheDocument()
  })

  expect(screen.getByText('12 issues')).toBeInTheDocument()
  expect(screen.queryByRole('button', { name: 'Expand' })).not.toBeInTheDocument()
  expect(transport.calls('GET /api/v2/threads/1/issues')).toEqual([])
})

/**
 * Regression coverage for #8260: series tags are assigned and removed inside
 * the canonical Edit Series workflow, and an issue inside Edit Series can be
 * tagged on its own without tagging the series or sibling issues.
 */
import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, expect, it } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryClient } from '../query/queryClient'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { Tag } from '../services/api-tags'

let transport: ReadingListTransport
let totalIssues: number | null
let seriesAssigned = false
let issueAssigned = false

const physical: Tag = {
  id: 1,
  name: 'Physical',
  normalized_name: 'physical',
  scope: 'private',
  owner_user_id: 1,
  color: '#3B82F6',
  created_at: '',
  updated_at: '',
}

function effective(targetType: string, targetId: number, assigned: boolean) {
  return {
    data: {
      target_type: targetType,
      target_id: targetId,
      direct_tags: assigned ? [physical] : [],
      effective_tags: assigned
        ? [{ tag: physical, direct: true, sources: [{ target_type: targetType, target_id: targetId, display_name: 'Saga' }] }]
        : [],
    },
  }
}

const handlers: HandlerMap = {
  'GET /api/v2/auth/csrf': () => ({ data: { csrf_token: 'x' } }),
  'GET /api/v2/users/me/preferences': () => ({ data: { user_id: 1, default_reading_list_mode: 'strict' } }),
  'GET /api/v2/threads/1': () => ({
    data: { id: 1, title: 'Saga', total_issues: totalIssues, issues_remaining: 2, status: 'active' },
  }),
  'GET /api/v2/threads/1/connections': () => ({ data: { thread_id: 1, connected_threads: [] } }),
  'GET /api/v2/threads/1/creatorCredits': () => ({ data: { thread_id: 1, issues: [] } }),
  'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
  'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
  'GET /api/v2/threads/1/issues': () => ({
    data: {
      issues: [
        { id: 5, thread_id: 1, issue_number: '5', status: 'unread', read_at: null, created_at: 'now' },
        { id: 6, thread_id: 1, issue_number: '6', status: 'unread', read_at: null, created_at: 'now' },
      ],
      next_page_token: null,
      total_count: 2,
      page_size: 100,
    },
  }),
  'GET /api/v2/tags': () => ({ data: { tags: [physical] } }),
  'GET /api/v2/tags/effective/threads/1': () => effective('Thread', 1, seriesAssigned),
  'GET /api/v2/tags/effective/threads/1/issues': () => ({ data: { thread_id: 1, issues: [] } }),
  'GET /api/v2/tags/effective/issues/5': () => effective('Issue', 5, issueAssigned),
  'GET /api/v2/tags/effective/issues/6': () => effective('Issue', 6, false),
  'POST /api/v2/tags/1/assignments': (request) => {
    const body = jsonBody<{ target_type: string; target_id: number }>(request)
    if (body.target_type === 'Thread') seriesAssigned = true
    if (body.target_type === 'Issue' && body.target_id === 5) issueAssigned = true
    return { data: {} }
  },
  'DELETE /api/v2/tags/1/assignments/Thread/1': () => {
    seriesAssigned = false
    return { data: {} }
  },
  'DELETE /api/v2/tags/1/assignments/Issue/5': () => {
    issueAssigned = false
    return { data: {} }
  },
  'POST /api/v2/reading-boundaries': () => ({
    data: {
      threads: { 1: { thread_id: 1, state: 'available', summary: 'Available', blockers: [] } },
      evaluator: 'enabled',
    },
  }),
  'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
  'POST /api/v2/threads:explainEligibility': () => ({
    data: { threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } },
  }),
  'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  'GET /api/v2/issues/cards': () => ({ data: { items: [] } }),
}

async function renderPage() {
  const result = render(
    <MemoryRouter initialEntries={['/thread/1']}>
      <ToastProvider>
        <Routes>
          <Route path="/thread/:id" element={<ThreadDetailView />} />
        </Routes>
      </ToastProvider>
    </MemoryRouter>,
  )
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  return result
}

function assignmentBodies() {
  return transport
    .calls('POST /api/v2/tags/1/assignments')
    .map((request) => jsonBody<{ target_type: string; target_id: number }>(request))
}

function deletePaths() {
  return transport
    .ledger.requests()
    .filter((request) => request.method === 'DELETE')
    .map((request) => request.path)
}

beforeEach(() => {
  queryClient.clear()
  totalIssues = null
  seriesAssigned = false
  issueAssigned = false
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  transport.restore()
})

it('assigns the existing private physical tag to the series within Edit Series, then removes it (#8260)', async () => {
  await renderPage()
  const user = userEvent.setup()

  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await waitFor(() => expect(screen.getByRole('heading', { name: /edit series/i })).toBeInTheDocument())
  expect(screen.getByText(/Tag changes save immediately/i)).toBeInTheDocument()

  await user.click(screen.getByRole('button', { name: /Edit series tags/i }))
  await waitFor(() => expect(screen.getByLabelText('New tag name')).toBeInTheDocument())

  // Searching for the existing private tag reuses it instead of creating a duplicate.
  await user.type(screen.getByLabelText('New tag name'), 'Physical')
  await waitFor(() => expect(screen.getByRole('button', { name: 'Use “Physical”' })).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Use “Physical”' }))
  await waitFor(() => expect(screen.getByText(/Added “Physical”.|Used existing tag/)).toBeInTheDocument())
  expect(assignmentBodies()).toEqual([{ target_type: 'Thread', target_id: 1 }])

  await user.click(within(screen.getByRole('dialog', { name: 'Edit Series' })).getByRole('button', { name: 'Remove tag Physical' }))
  await waitFor(() => expect(screen.getByText(/Removed “Physical”.|Removed direct/)).toBeInTheDocument())
  expect(deletePaths()).toEqual(['/api/v2/tags/1/assignments/Thread/1'])
})

it('tags one issue inside Edit Series without tagging the series or siblings (#8260)', async () => {
  totalIssues = 2
  await renderPage()
  const user = userEvent.setup()

  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await waitFor(() => expect(screen.getByRole('heading', { name: /edit series/i })).toBeInTheDocument())

  await user.click(await screen.findByRole('button', { name: 'Edit tags for issue #5' }))
  expect(screen.getByText('Issue #5 tags (this issue only)')).toBeInTheDocument()
  await waitFor(() => expect(screen.getByLabelText('New tag name')).toBeInTheDocument())

  await user.type(screen.getByLabelText('New tag name'), 'Physical')
  await waitFor(() => expect(screen.getByRole('button', { name: 'Use “Physical”' })).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Use “Physical”' }))
  await waitFor(() => expect(screen.getByText(/Added “Physical”.|Used existing tag/)).toBeInTheDocument())
  // Exactly one assignment, targeting issue #5 alone: no series, no sibling.
  expect(assignmentBodies()).toEqual([{ target_type: 'Issue', target_id: 5 }])

  await user.click(within(screen.getByRole('dialog', { name: 'Edit Series' })).getByRole('button', { name: 'Remove tag Physical' }))
  await waitFor(() => expect(screen.getByText(/Removed “Physical”.|Removed direct/)).toBeInTheDocument())
  expect(deletePaths()).toEqual(['/api/v2/tags/1/assignments/Issue/5'])
})

/**
 * Regression coverage for #8260: series tags are assigned and removed inside
 * the canonical Edit Series workflow instead of a separate tag editor.
 *
 * Covers the real series-edit entry point: open Edit Series, open its Tags
 * section, search for and assign the existing private `physical` tag without
 * creating a duplicate, then remove it — all without leaving Edit Series.
 */
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, expect, it } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import type { Tag } from '../services/api-tags'

let transport: ReadingListTransport
let effectiveAssigned = false
let assignResponder: ((body: { target_type: string; target_id: number }) => LedgerResponse) | undefined
let unassignResponder: (() => LedgerResponse) | undefined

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

const servedThread = {
  id: 1,
  title: 'Saga',
  total_issues: null,
  issues_remaining: 5,
  status: 'active',
}

const handlers: HandlerMap = {
  'GET /api/v2/auth/csrf': () => ({ data: { csrf_token: 'x' } }),
  'GET /api/v2/users/me/preferences': () => ({ data: { user_id: 1, default_reading_list_mode: 'strict' } }),
  'GET /api/v2/threads/1': () => ({ data: servedThread }),
  'GET /api/v2/threads/1/connections': () => ({ data: { thread_id: 1, connected_threads: [] } }),
  'GET /api/v2/threads/1/creatorCredits': () => ({ data: { thread_id: 1, issues: [] } }),
  'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
  'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
  'GET /api/v2/threads/1/issues': () => ({
    data: { issues: [], next_page_token: null, total_count: 0, page_size: 100 },
  }),
  'GET /api/v2/tags': () => ({ data: { tags: [physical] } }),
  'GET /api/v2/tags/effective/threads/1': () => ({
    data: {
      target_type: 'Thread',
      target_id: 1,
      direct_tags: effectiveAssigned ? [physical] : [],
      effective_tags: effectiveAssigned
        ? [{ tag: physical, direct: true, sources: [{ target_type: 'Thread', target_id: 1, display_name: 'Saga' }] }]
        : [],
    },
  }),
  'POST /api/v2/tags/1/assignments': (request) => {
    if (assignResponder) return assignResponder(jsonBody(request))
    return { data: {} }
  },
  'DELETE /api/v2/tags/1/assignments/Thread/1': () => {
    if (unassignResponder) return unassignResponder()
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

beforeEach(() => {
  effectiveAssigned = false
  assignResponder = undefined
  unassignResponder = undefined
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  transport.restore()
})

it('assigns the existing private physical tag to the series within Edit Series, then removes it (#8260)', async () => {
  assignResponder = () => { effectiveAssigned = true; return { data: {} } }
  unassignResponder = () => { effectiveAssigned = false; return { data: {} } }

  await renderPage()
  const user = userEvent.setup()

  // Enter the canonical Edit Series workflow.
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await waitFor(() => expect(screen.getByRole('heading', { name: /edit series/i })).toBeInTheDocument())

  // Open the series Tags section from inside Edit Series (no separate editor).
  await user.click(screen.getByRole('button', { name: /Edit series tags/i }))
  await waitFor(() => expect(screen.getByLabelText('New tag name')).toBeInTheDocument())

  // Searching for the existing private tag reuses it instead of creating a duplicate.
  await user.type(screen.getByLabelText('New tag name'), 'Physical')
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Use “Physical”' })).toBeInTheDocument(),
  )
  await user.click(screen.getByRole('button', { name: 'Use “Physical”' }))
  await waitFor(() =>
    expect(screen.getByText(/Added “Physical”.|Used existing tag/)).toBeInTheDocument(),
  )

  // The assignment mutation targets the series, not an issue.
  expect(
    jsonBody<{ target_type: string; target_id: number }>(
      transport.calls('POST /api/v2/tags/1/assignments')[0]!,
    ),
  ).toEqual({ target_type: 'Thread', target_id: 1 })

  // Remove the series tag without leaving the workflow.
  await user.click(screen.getByRole('button', { name: 'Remove tag Physical' }))
  await waitFor(() =>
    expect(screen.getByText(/Removed “Physical”.|Removed direct/)).toBeInTheDocument(),
  )
  expect(
    transport.ledger.requests().filter(
      (r) => r.method === 'DELETE' && r.path === '/api/v2/tags/1/assignments/Thread/1',
    ),
  ).toHaveLength(1)
})

it('does not expose a standalone series tag editor on the series details page (#8260)', async () => {
  await renderPage()
  // Tags remain visible read-only; there is no independent "Edit tags" surface
  // for the series outside Edit Series.
  expect(screen.queryByRole('button', { name: /Edit tags/i })).not.toBeInTheDocument()
  expect(screen.getByText('Tags')).toBeInTheDocument()
})

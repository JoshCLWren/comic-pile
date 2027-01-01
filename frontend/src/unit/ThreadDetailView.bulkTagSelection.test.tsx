import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useNavigate } from 'react-router-dom'
import { afterEach, beforeEach, expect, it } from 'vitest'

import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryClient } from '../query/queryClient'
import type { Tag } from '../services/api-tags'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'

// #3709: the bulk-tag lifecycle must clear a controlled selection on success,
// retain it on failure, and survive re-render/navigation without resurrecting
// stale state. The real page, hooks, and bulk-tag toolbar run against the
// shared transport double; only selection state is component-local.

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

interface ServedThread {
  id: number
  title: string
  issues_remaining: number
  queue_position: number
  status: string
  total_issues: number | null
  next_unread_issue_number: string | null
  notes: string | null
}

function threadRecord(id = 1, title = 'Saga'): ServedThread {
  return {
    id,
    title,
    issues_remaining: 2,
    queue_position: 1,
    status: 'active',
    total_issues: 2,
    next_unread_issue_number: '1',
    notes: null,
  }
}

let transport: ReadingListTransport
let servedThread: ServedThread
let bulkAssignResponses: LedgerResponse[]

beforeEach(() => {
  queryClient.clear()
  servedThread = threadRecord()
  bulkAssignResponses = []
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': () => ({ data: servedThread }),
    'GET /api/v2/threads/2': () => ({ data: threadRecord(2, 'Other') }),
    'PATCH /api/v2/threads/1': () => ({ data: {} }),
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [
          { id: 1, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
          { id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
        ],
        next_page_token: null,
        total_count: 2,
        page_size: 100,
      },
    }),
    'GET /api/v2/threads/2/issues': () => ({
      data: { issues: [], next_page_token: null, total_count: 0, page_size: 100 },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [bulkTag] } }),
    'POST /api/v2/tags/1/assignment-batches': () =>
      (bulkAssignResponses.length > 0 ? bulkAssignResponses.shift()! : { data: bulkSuccess }),
    'POST /api/v2/reading-boundaries': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return {
        data: {
          evaluator: 'enabled',
          threads: Object.fromEntries(body.thread_ids.map((id) => [
            id,
            { thread_id: id, state: 'available', summary: 'Available now', blockers: [] },
          ])),
        },
      }
    },
    'POST /api/v2/threads:explainEligibility': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return {
        data: {
          threads: Object.fromEntries(body.thread_ids.map((id) => [
            id,
            { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] },
          ])),
        },
      }
    },
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
  }
  for (const id of [1, 2]) {
    handlers[`GET /api/v2/threads/${id}/creatorCredits`] = () => ({ data: { issues: [], next_page_token: null } })
    handlers[`GET /api/v2/threads/${id}/connections`] = () => ({ data: { connected_threads: [] } })
    handlers[`GET /api/v2/threads/${id}/dependencies`] = () => ({ data: { blocking: [], blocked_by: [] } })
    handlers[`GET /api/v2/threads/${id}/issueDependencies`] = () => ({ data: { issues: [] } })
    handlers[`GET /api/v2/tags/effective/threads/${id}`] = () => ({
      data: { target_type: 'Thread', target_id: id, direct_tags: [], effective_tags: [] },
    })
    handlers[`GET /api/v2/tags/effective/threads/${id}/issues`] = () => ({ data: { thread_id: id, issues: [] } })
    handlers[`GET /api/v2/issues/${id}/dependencies`] = () => ({ data: { incoming: [], outgoing: [] } })
    handlers[`GET /api/v2/tags/effective/issues/${id}`] = () => ({
      data: { target_type: 'Issue', target_id: id, direct_tags: [], effective_tags: [] },
    })
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

function RouteHarness() {
  const navigate = useNavigate()
  return (
    <>
      <button type="button" onClick={() => navigate('/thread/2')}>go to thread 2</button>
      <button type="button" onClick={() => navigate('/thread/1')}>go to thread 1</button>
      <button type="button" onClick={() => navigate('/thread/1?issue=2')}>deep link issue 2</button>
      <ThreadDetailView />
    </>
  )
}

function renderPage() {
  return render(
    <MemoryRouter initialEntries={['/thread/1']}>
      <ToastProvider>
        <Routes>
          <Route path="/thread/:id" element={<RouteHarness />} />
        </Routes>
      </ToastProvider>
    </MemoryRouter>,
  )
}

async function selectTwoIssues(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Select' }))
  await user.click(screen.getByRole('checkbox', { name: 'Select issue #1' }))
  await user.click(screen.getByRole('checkbox', { name: 'Select issue #2' }))
}

function expectToolbar() {
  expect(
    screen.getByRole('toolbar', { name: 'Bulk tag editing for 2 selected issues' }),
  ).toBeInTheDocument()
}

function expectBothChecked() {
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).toBeChecked()
}

it('clears the selection on success, keeps SELECT actionable, and drops the stale result on a fresh selection (#3709)', async () => {
  const user = userEvent.setup()
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  expectBothChecked()
  await user.click(await screen.findByRole('button', { name: 'Private 1' }))
  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))

  await waitFor(() => expect(screen.queryByRole('toolbar')).not.toBeInTheDocument())
  expect(screen.getByText('Tagged “Private 1” on 2 of 2 selected issues.')).toBeInTheDocument()
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
  // SELECT mode stays armed, so a second bulk op needs no exit/re-entry.
  expect(screen.getByRole('button', { name: 'Done' })).toHaveAttribute('aria-pressed', 'true')

  // Starting a fresh selection retires the completed operation's notice.
  await user.click(screen.getByRole('checkbox', { name: 'Select issue #1' }))
  expect(
    screen.queryByText('Tagged “Private 1” on 2 of 2 selected issues.'),
  ).not.toBeInTheDocument()
  expect(
    screen.getByRole('toolbar', { name: 'Bulk tag editing for 1 selected issue' }),
  ).toBeInTheDocument()
})

it('retains a failed selection and error across a focus-refetch re-render, then clears on retry (#3709)', async () => {
  bulkAssignResponses.push(
    { status: 400, data: { detail: 'Tag is managed by an admin' } },
    { data: bulkSuccess },
  )
  const user = userEvent.setup()
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  await user.click(await screen.findByRole('button', { name: 'Private 1' }))
  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))

  expect(await screen.findByRole('alert')).toHaveTextContent('Tag is managed by an admin')
  expectToolbar()
  expectBothChecked()

  // A genuine window-focus refetch re-renders the page with a visibly renamed
  // thread record; the failed selection and error must survive it.
  servedThread = threadRecord(1, 'Saga renamed')
  Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' })
  fireEvent.focus(window)
  await waitFor(() => expect(screen.getByText('Saga renamed')).toBeInTheDocument())
  expect(screen.getByRole('alert')).toHaveTextContent('Tag is managed by an admin')
  expectToolbar()
  expectBothChecked()

  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))
  await waitFor(() => expect(screen.queryByRole('toolbar')).not.toBeInTheDocument())
  expect(transport.calls('POST /api/v2/tags/1/assignment-batches')).toHaveLength(2)
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
})

it('resets bulk selection on cross-thread navigation and starts clean on re-entry (#3709)', async () => {
  const user = userEvent.setup()
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  expectBothChecked()

  await user.click(screen.getByRole('button', { name: 'go to thread 2' }))
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Select' })).toBeInTheDocument(),
  )
  expect(screen.queryByRole('checkbox', { name: 'Select issue #1' })).not.toBeInTheDocument()
  expect(screen.getByRole('button', { name: 'Select' })).toHaveAttribute('aria-pressed', 'false')

  await user.click(screen.getByRole('button', { name: 'go to thread 1' }))
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Select' }))
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
  expect(screen.queryByRole('toolbar')).not.toBeInTheDocument()
})

it('preserves a live selection across same-thread ?issue= deep-link navigation (#3709)', async () => {
  const user = userEvent.setup()
  renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  expectBothChecked()

  await user.click(screen.getByRole('button', { name: 'deep link issue 2' }))
  await waitFor(() =>
    expect(document.querySelector('.issue-deep-link-target')).not.toBeNull(),
  )
  expectBothChecked()
  expectToolbar()
})

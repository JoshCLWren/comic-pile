import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useNavigate } from 'react-router-dom'
import { afterEach, beforeEach, expect, it } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryKeys } from '../query/queryKeys'
import { queryClient } from '../query/queryClient'
import type { IssueListResponse, Thread } from '../types'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

type QueuedResponse = LedgerResponse | Promise<LedgerResponse>

function threadResult(id: number): Thread {
  // SAFETY: the thread fixture supplies only the fields the view reads on this route
  return {
    id,
    title: id === 1 ? 'Saga' : 'Monstress',
    issues_remaining: 1,
    queue_position: id,
    status: 'active',
    total_issues: 1,
    next_unread_issue_number: '1',
    notes: null,
  } as Thread
}

function issueResult(threadId: number): IssueListResponse {
  return {
    issues: [{
      id: threadId,
      thread_id: threadId,
      issue_number: threadId === 1 ? 'Saga 1' : 'Monstress 1',
      status: 'unread',
      read_at: null,
      created_at: 'now',
    }],
    next_page_token: null,
    total_count: 1,
    page_size: 100,
  }
}

function deferred() {
  let resolve!: (value: LedgerResponse) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<LedgerResponse>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise
    reject = rejectPromise
  })
  return { promise, resolve, reject }
}

let transport: ReadingListTransport
let detailFor: (id: number) => QueuedResponse
let issuesFor: (id: number) => QueuedResponse

beforeEach(() => {
  detailFor = (id) => ({ data: threadResult(id) })
  issuesFor = (id) => ({ data: issueResult(id) })
  const handlers: HandlerMap = {
    'GET /api/v2/threads': () => ({ data: { threads: [], next_page_token: null } }),
    'POST /api/v2/threads:explainEligibility': () => ({ data: { threads: {} } }),
    'POST /api/v2/reading-boundaries': () => ({ data: { threads: {}, evaluator: 'unavailable' } }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
  }
  for (const id of [1, 2]) {
    handlers[`GET /api/v2/threads/${id}`] = () => detailFor(id)
    handlers[`GET /api/v2/threads/${id}/issues`] = () => issuesFor(id)
    handlers[`GET /api/v2/threads/${id}/creatorCredits`] = () => ({ data: { issues: [], next_page_token: null } })
    handlers[`GET /api/v2/threads/${id}/connections`] = () => ({ data: { connected_threads: [] } })
    handlers[`GET /api/v2/threads/${id}/dependencies`] = () => ({ data: { blocking: [], blocked_by: [] } })
    handlers[`GET /api/v2/threads/${id}/issueDependencies`] = () => ({ data: { issues: [] } })
    handlers[`GET /api/v2/tags/effective/threads/${id}`] = () => ({
      data: { target_type: 'Thread', target_id: id, direct_tags: [], effective_tags: [] },
    })
    handlers[`GET /api/v2/tags/effective/threads/${id}/issues`] = () => ({ data: { thread_id: id, issues: [] } })
    handlers[`GET /api/v2/tags/effective/issues/${id}`] = () => ({
      data: { target_type: 'Issue', target_id: id, direct_tags: [], effective_tags: [] },
    })
    handlers[`GET /api/v2/issues/${id}/dependencies`] = () => ({ data: { incoming: [], outgoing: [] } })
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
      <ThreadDetailView />
    </>
  )
}

function renderView(initialPath = '/thread/1') {
  return render(
    <MemoryRouter initialEntries={[initialPath]}>
      <ToastProvider>
        <Routes>
          <Route path="/thread/:id" element={<RouteHarness />} />
        </Routes>
      </ToastProvider>
    </MemoryRouter>,
  )
}

it('clears loaded issues and fetches the new thread after a route change', async () => {
  const user = userEvent.setup()
  renderView()

  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #Saga 1 in Saga' })).toBeInTheDocument())

  await user.click(screen.getByRole('button', { name: 'go to thread 2' }))

  await waitFor(() => expect(screen.getByText('Monstress')).toBeInTheDocument())
  expect(screen.queryByRole('group', { name: 'Issue #Saga 1 in Saga' })).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #Monstress 1 in Monstress' })).toBeInTheDocument())

  expect(transport.calls('GET /api/v2/threads/1/issues')).toHaveLength(1)
  expect(transport.calls('GET /api/v2/threads/1/issues')[0]?.query.page_size).toEqual(['100'])
  expect(transport.calls('GET /api/v2/threads/2/issues')).toHaveLength(1)
  expect(transport.calls('GET /api/v2/threads/2/issues')[0]?.query.page_size).toEqual(['100'])
})

it('keys thread and issue caches per thread so stale issue responses never leak', async () => {
  const user = userEvent.setup()
  const firstIssues = deferred()
  issuesFor = (id) => (id === 1 ? firstIssues.promise : { data: issueResult(id) })
  renderView()

  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await user.click(screen.getByRole('button', { name: 'go to thread 2' }))
  await waitFor(() => expect(screen.getByText('Monstress')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #Monstress 1 in Monstress' })).toBeInTheDocument())

  firstIssues.resolve({ data: issueResult(1) })
  await waitFor(() => expect(screen.queryByText('#Saga 1')).not.toBeInTheDocument())

  await waitFor(() => {
    const threadOne = queryClient.getQueryData<{ pages: IssueListResponse[] }>(
      queryKeys.thread.issuePages(1),
    )
    expect(threadOne?.pages[0]?.issues[0]?.issue_number).toBe('Saga 1')
  })
  const threadTwo = queryClient.getQueryData<{ pages: IssueListResponse[] }>(
    queryKeys.thread.issuePages(2),
  )
  expect(threadTwo?.pages[0]?.issues[0]?.issue_number).toBe('Monstress 1')
})

it('keys thread detail caches per thread so stale thread failures never leak', async () => {
  const user = userEvent.setup()
  const firstRequest = deferred()
  detailFor = (id) => (id === 1 ? firstRequest.promise : { data: threadResult(id) })
  renderView()

  await user.click(screen.getByRole('button', { name: 'go to thread 2' }))
  await waitFor(() => expect(screen.getByText('Monstress')).toBeInTheDocument())

  const rejectedRequest = deferred()
  detailFor = (id) => (id === 1 ? rejectedRequest.promise : { data: threadResult(id) })
  await user.click(screen.getByRole('button', { name: 'go to thread 1' }))
  await user.click(screen.getByRole('button', { name: 'go to thread 2' }))
  await waitFor(() => expect(screen.getByText('Monstress')).toBeInTheDocument())
  firstRequest.resolve({ data: threadResult(1) })
  rejectedRequest.reject(new Error('stale failure'))
  // Suppress unhandled rejection from stale query that was unmounted
  rejectedRequest.promise.catch(() => {})
  await waitFor(() => expect(screen.queryByText('stale failure')).not.toBeInTheDocument())

  const saga = queryClient.getQueryData<Thread>(queryKeys.thread.detail(1))
  expect(saga?.title).toBe('Saga')
  const monstress = queryClient.getQueryData<Thread>(queryKeys.thread.detail(2))
  expect(monstress?.title).toBe('Monstress')
})

it('handles a route without a thread id without making requests', async () => {
  render(
    <MemoryRouter>
      <ToastProvider>
        <ThreadDetailView />
      </ToastProvider>
    </MemoryRouter>,
  )

  await waitFor(() => expect(screen.getByText('Series not found')).toBeInTheDocument())
  expect(transport.ledger.requests().filter((request) => request.path.startsWith('/api/v2/threads'))).toEqual([])
})

it('handles a non-numeric thread id without making requests', async () => {
  renderView('/thread/abc')

  await waitFor(() => expect(screen.getByText('Series not found')).toBeInTheDocument())
  expect(transport.ledger.requests().filter((request) => request.path.startsWith('/api/v2/threads'))).toEqual([])
})

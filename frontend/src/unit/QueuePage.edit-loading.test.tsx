import { act, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import QueuePage from '../pages/QueuePage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { Issue, IssueListResponse } from '../types'

class NoopIntersectionObserver {
  observe(): void {
    /* no-op */
  }
  unobserve(): void {
    /* no-op */
  }
  disconnect(): void {
    /* no-op */
  }
  takeRecords(): IntersectionObserverEntry[] {
    return []
  }
}

interface Deferred<T> {
  promise: Promise<T>
  resolve: (value: T) => void
  reject: (reason?: unknown) => void
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

const MIGRATED_THREAD = {
  id: 1,
  title: 'Saga',
  status: 'active',
  queue_position: 1,
  issues_remaining: 5,
  total_issues: 6,
  is_blocked: false,
  blocking_reasons: [],
  created_at: '2026-03-08T00:00:00Z',
  last_activity_at: null,
}

const UNMIGRATED_THREAD = {
  id: 7,
  title: 'Descender',
  status: 'active',
  queue_position: 1,
  issues_remaining: 3,
  total_issues: null,
  is_blocked: false,
  blocking_reasons: [],
  created_at: '2026-03-08T00:00:00Z',
  last_activity_at: null,
}

function issue(id: number, issueNumber: string, status: Issue['status'], readAt: string | null): Issue {
  return { id, issue_number: issueNumber, status, thread_id: 1, read_at: readAt, created_at: '2026-01-01T00:00:00Z' }
}

type IssuesMode =
  | { kind: 'deferred'; gate: Deferred<IssueListResponse> }
  | { kind: 'fail-first'; first: Deferred<IssueListResponse>; full: IssueListResponse }
  | { kind: 'partial-first'; partial: IssueListResponse; full: IssueListResponse }
  | { kind: 'full'; full: IssueListResponse }

let transport: ReadingListTransport
let servedThreads: Array<typeof MIGRATED_THREAD | typeof UNMIGRATED_THREAD>
let issuesMode: IssuesMode
let issuesCalls: number

function threadUpdates() {
  return transport.ledger.requests().filter((r) => r.method === 'PATCH' && /^\/api\/v2\/threads\/\d+$/.test(r.path))
}

function issuesListRequests() {
  return transport.ledger.requests().filter((r) => r.method === 'GET' && /\/threads\/\d+\/issues$/.test(r.path))
}

function renderQueue() {
  render(
    <BrowserRouter>
      <ToastProvider>
        <BugReportRestoreProvider>
          <PositionMenuProvider>
            <QueuePage />
          </PositionMenuProvider>
        </BugReportRestoreProvider>
      </ToastProvider>
    </BrowserRouter>,
  )
}

async function openEditSeries(user: ReturnType<typeof userEvent.setup>) {
  await user.click((await screen.findAllByRole('button', { name: /series actions/i }))[0]!)
  await user.click(await screen.findByRole('menuitem', { name: /edit series/i }))
  expect(screen.getByRole('heading', { name: /edit series/i })).toBeInTheDocument()
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  servedThreads = [MIGRATED_THREAD]
  issuesMode = { kind: 'full', full: { issues: [], total_count: 0, page_size: 100, next_page_token: null } }
  issuesCalls = 0
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      if (collection === 'completed') {
        return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
      }
      const term = request.query.search?.[0]?.toLowerCase()
      const rows = term ? servedThreads.filter((t) => t.title.toLowerCase().includes(term)) : servedThreads
      return {
        data: {
          threads: rows,
          next_page_token: null,
          total_count: rows.length,
          active_count: servedThreads.length,
          filtered_count: rows.length,
        },
      }
    },
    'GET /api/v2/threads/1/issues': () => {
      issuesCalls += 1
      const mode = issuesMode
      if (mode.kind === 'deferred') return mode.gate.promise.then((data) => ({ data }))
      if (mode.kind === 'fail-first') {
        return issuesCalls === 1 ? mode.first.promise.then((data) => ({ data })) : { data: mode.full }
      }
      if (mode.kind === 'partial-first') {
        return { data: issuesCalls === 1 ? mode.partial : mode.full }
      }
      return { data: mode.full }
    },
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'PATCH /api/v2/threads/1': () => ({ data: { ...MIGRATED_THREAD } }),
    'PATCH /api/v2/threads/7': () => ({ data: { ...UNMIGRATED_THREAD } }),
    // The edit dialog debounces a duplicate-title check; answer it so a loaded
    // machine can never turn that debounce into an unhandled request.
    'POST /api/v2/threads:checkDuplicates': () => ({ data: { matches: [] } }),
    'GET /api/v2/dependencies/blocked': () => ({ data: [] }),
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
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
    // The advisory duplicate lookup is debounced, so under load it can land
    // before teardown. It is read-only; answer it instead of leaking a request.
    'POST /api/v2/threads:checkDuplicates': () => ({ data: { matches: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.unstubAllGlobals()
  expect(unhandled).toEqual([])
})

describe('Edit Series loading gate (#3443)', () => {
  it('keeps Save disabled while issues load after a reload plus search, then saves with one click', async () => {
    const issuesRequest = deferred<IssueListResponse>()
    issuesMode = { kind: 'deferred', gate: issuesRequest }

    const user = userEvent.setup({ delay: null })
    renderQueue()

    // Repro shape: search immediately after a fresh /queue load, then edit.
    fireEvent.change(await screen.findByPlaceholderText('Search...'), { target: { value: 'Saga' } })
    await waitFor(() =>
      expect(
        transport.ledger.requests().some(
          (r) => r.method === 'GET' && r.path === '/api/v2/threads' && r.query.search?.[0] === 'Saga',
        ),
      ).toBe(true),
    )
    await openEditSeries(user)

    // While the issue list request is in flight the Save button is disabled
    // and explains why; the first click cannot be silently dropped.
    const loadingButton = await screen.findByRole('button', { name: /loading issues/i })
    expect(loadingButton).toBeDisabled()
    expect(screen.getAllByText(/loading issues/i).length).toBeGreaterThan(0)
    expect(threadUpdates()).toEqual([])

    await act(async () => {
      issuesRequest.resolve({
        issues: [
          issue(11, '1', 'unread', null),
          issue(12, '2', 'read', '2026-01-02T00:00:00Z'),
        ],
        total_count: 2,
        page_size: 100,
        next_page_token: null,
      })
    })

    const saveButton = await screen.findByRole('button', { name: /save changes/i })
    await waitFor(() => expect(saveButton).toBeEnabled())

    // Exactly one click sends exactly one PUT.
    await user.click(saveButton)
    await waitFor(() => expect(threadUpdates()).toHaveLength(1))
    expect(jsonBody<{ title?: string }>(threadUpdates()[0]!).title).toBe('Saga')
  })

  it('enables Save immediately for an unmigrated thread so it can never deadlock', async () => {
    servedThreads = [UNMIGRATED_THREAD]

    const user = userEvent.setup({ delay: null })
    renderQueue()
    await openEditSeries(user)

    const saveButton = await screen.findByRole('button', { name: /save changes/i })
    expect(saveButton).toBeEnabled()
    expect(saveButton).toHaveTextContent('Save Changes')
    expect(issuesListRequests()).toEqual([])

    await user.click(saveButton)
    await waitFor(() => expect(threadUpdates()).toHaveLength(1))
  })

  it('shows an error with retry when the issue load fails, then recovers on retry', async () => {
    const failingRequest = deferred<IssueListResponse>()
    issuesMode = {
      kind: 'fail-first',
      first: failingRequest,
      full: {
        issues: [issue(11, '1', 'unread', null)],
        total_count: 1,
        page_size: 100,
        next_page_token: null,
      },
    }

    const user = userEvent.setup({ delay: null })
    renderQueue()
    await openEditSeries(user)

    // While the issue list request is in flight the Save button is disabled
    const loadingButton = await screen.findByRole('button', { name: /loading issues/i })
    expect(loadingButton).toBeDisabled()
    expect(threadUpdates()).toEqual([])

    // Fail the load; the Issues area names the failure and offers recovery
    await act(async () => {
      failingRequest.reject(new Error('load failed'))
    })

    expect(await screen.findByText(/could not load issues/i)).toBeInTheDocument()
    const retryButton = screen.getByRole('button', { name: /retry/i })

    // Save STAYS disabled while in a load error state,
    // because it cannot be safe to save until a full load succeeds.
    const saveButton = await screen.findByRole('button', { name: /loading issues/i })
    expect(saveButton).toBeDisabled()

    await user.click(retryButton)
    await waitFor(() => expect(screen.getByTestId('issue-pill-11')).toBeInTheDocument())

    const finalSaveButton = await screen.findByRole('button', { name: /save changes/i })
    expect(finalSaveButton).toBeEnabled()
    await user.click(finalSaveButton)
    await waitFor(() => expect(threadUpdates()).toHaveLength(1))
  })

  it('keeps Save blocked when the issue list loads partially, then saves after a complete retry', async () => {
    // The server reports three issues, but the pagination ends after two, so
    // the dialog never holds the whole series (#3764).
    issuesMode = {
      kind: 'partial-first',
      partial: {
        issues: [
          issue(11, '1', 'unread', null),
          issue(12, '2', 'read', '2026-01-02T00:00:00Z'),
        ],
        total_count: 3,
        page_size: 100,
        next_page_token: null,
      },
      full: {
        issues: [
          issue(11, '1', 'unread', null),
          issue(12, '2', 'read', '2026-01-02T00:00:00Z'),
          issue(13, '3', 'unread', null),
        ],
        total_count: 3,
        page_size: 100,
        next_page_token: null,
      },
    }

    const user = userEvent.setup({ delay: null })
    renderQueue()
    await openEditSeries(user)

    // The truncated list is refused, so Save stays blocked and nothing is
    // written from a partial load.
    expect(await screen.findByText(/could not load all issues/i)).toBeInTheDocument()
    const blockedSaveButton = screen.getByRole('button', { name: /loading issues/i })
    expect(blockedSaveButton).toBeDisabled()
    expect(threadUpdates()).toEqual([])
    expect(transport.ledger.requests().filter((r) => r.method === 'POST' && r.path === '/api/v2/issues')).toEqual([])

    // A complete retry restores the list and saving.
    await user.click(screen.getByRole('button', { name: /retry/i }))
    await waitFor(() => expect(screen.getByTestId('issue-pill-13')).toBeInTheDocument())

    const saveButton = await screen.findByRole('button', { name: /save changes/i })
    await waitFor(() => expect(saveButton).toBeEnabled())
    await user.click(saveButton)
    await waitFor(() => expect(threadUpdates()).toHaveLength(1))
  })

  it('shows an explicit empty state when a migrated thread has no issues', async () => {
    issuesMode = { kind: 'full', full: { issues: [], total_count: 0, page_size: 100, next_page_token: null } }

    const user = userEvent.setup({ delay: null })
    renderQueue()
    await openEditSeries(user)

    expect(await screen.findByText(/no issues yet/i)).toBeInTheDocument()
    const saveButton = await screen.findByRole('button', { name: /save changes/i })
    await waitFor(() => expect(saveButton).toBeEnabled())

    await user.click(saveButton)
    await waitFor(() => expect(threadUpdates()).toHaveLength(1))
  })
})

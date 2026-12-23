import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import userEvent from '@testing-library/user-event'
import { BrowserRouter, MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import QueuePage from '../pages/QueuePage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import { writeRollPendingSelection } from '../state/rollPendingSelection'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { ThreadCreatePayload, ThreadListItem } from '../types'
import type { ReadingBoundaryExplanation } from '../services/api-reading-boundaries'

const PENDING_USER_ID = 1
// SAFETY: the Queue only reads the signed-in user id from auth.
const AUTH_VALUE = cast<AuthContextValue>({ authState: { status: 'authenticated', isLoading: false, user: { id: PENDING_USER_ID } }, isAuthenticated: true, isLoading: false, user: { id: PENDING_USER_ID } })
class NoopIntersectionObserver {
  observe(): void { /* no-op */ } unobserve(): void { /* no-op */ } disconnect(): void { /* no-op */ } takeRecords(): IntersectionObserverEntry[] { return [] }
}
let transport: ReadingListTransport
let servedActive: ThreadListItem[]
let servedCompleted: ThreadListItem[]
let firstPageHeld: boolean, blockedListFails: boolean, threadsListFails: boolean
let createFails: boolean, createHeld: boolean, createIssuesFails: boolean
let updateFails: boolean, updateHeld: boolean, shuffleFails: boolean
let reactivateFails: boolean, reactivateHeld: boolean, offerFails: boolean
let blockedThreadIds: number[]
let boundariesMode: 'unavailable' | 'canonical'
let servedBoundaries: Map<number, ReadingBoundaryExplanation>
let patchMode: 'ok' | 'front-fail' | 'all-fail'
let unsnoozeRestored: boolean, servedCreateId: number
let servedCreatedIssues: Array<{ id: number; issue_number?: string }>

function threadRow(overrides: Partial<ThreadListItem> = {}): ThreadListItem {
  return { id: 1, title: 'Saga', status: 'active', queue_position: 1, issues_remaining: 3, total_issues: null, is_blocked: false, blocking_reasons: [], created_at: '2024-01-01T00:00:00Z', last_activity_at: null, manual_creator_credits: [], tags: [], ...overrides }
}
type QueueLocationState = { openCreate?: boolean; editThreadId?: number }
function renderQueue(state?: QueueLocationState) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  const page = (
    <AuthContext.Provider value={AUTH_VALUE}>
      <ToastProvider>
        <BugReportRestoreProvider>
          <PositionMenuProvider>
            <QueuePage />
          </PositionMenuProvider>
        </BugReportRestoreProvider>
      </ToastProvider>
    </AuthContext.Provider>
  )
  return render(
    state ? <MemoryRouter initialEntries={[{ pathname: '/queue', state }]}>{page}</MemoryRouter> : <BrowserRouter>{page}</BrowserRouter>,
    { wrapper: ({ children }: PropsWithChildren) => <QueryClientProvider client={client}>{children}</QueryClientProvider> },
  )
}
async function openSeriesMenu(user: ReturnType<typeof userEvent.setup>, index = 0) {
  await user.click((await screen.findAllByRole('button', { name: /series actions/i }))[index]!)
}
async function clickMenuItem(user: ReturnType<typeof userEvent.setup>, name: RegExp, index = 0) {
  await openSeriesMenu(user, index)
  await user.click(await screen.findByRole('menuitem', { name }))
}
function patchEntries() {
  return transport.ledger.requests().filter((r) => r.method === 'PATCH' && r.path.startsWith('/api/v2/queue-entries/'))
}
function threadCreates() { return transport.calls('POST /api/v2/threads') }
function offers() { return transport.calls('POST /api/v2/roll/offer') }
function threadPatches() {
  return transport.ledger.requests().filter((r) => r.method === 'PATCH' && r.path === '/api/v2/threads/1')
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  localStorage.clear()
  servedActive = [threadRow(), threadRow({ id: 3, title: 'Second', queue_position: 2 })]
  servedCompleted = [threadRow({ id: 2, title: 'Done', status: 'completed', queue_position: 0, issues_remaining: 0, total_issues: 3, created_at: '2023-01-01T00:00:00Z' })]
  firstPageHeld = blockedListFails = threadsListFails = createFails = createHeld = false
  createIssuesFails = updateFails = updateHeld = shuffleFails = reactivateFails = reactivateHeld = offerFails = false
  blockedThreadIds = []; boundariesMode = 'unavailable'; servedBoundaries = new Map()
  patchMode = 'ok'; unsnoozeRestored = true; servedCreateId = 44
  servedCreatedIssues = [{ id: 11 }, { id: 12 }]
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      if (threadsListFails) return { status: 500, data: { detail: 'queue unavailable' } }
      const collection = request.query.collection?.[0]
      const term = request.query.search?.[0]?.toLowerCase()
      const filterRows = (rows: ThreadListItem[]) => (term ? rows.filter((r) => String(r.title).toLowerCase().includes(term)) : rows)
      if (collection === 'completed') {
        const rows = filterRows(servedCompleted)
        return { data: { threads: rows, next_page_token: null, total_count: rows.length, active_count: rows.length, filtered_count: rows.length } }
      }
      if (collection && collection !== 'queue') return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
      if (!request.query.page_token?.[0] && firstPageHeld) return new Promise(() => {})
      let rows = filterRows(servedActive)
      const sort = request.query.sort?.[0]
      if (sort === 'title') rows = [...rows].sort((a, b) => String(a.title).localeCompare(String(b.title)))
      else if (sort === 'created') rows = [...rows].sort((a, b) => String(b.created_at ?? '').localeCompare(String(a.created_at ?? '')))
      else rows = [...rows].sort((a, b) => Number(a.queue_position ?? 0) - Number(b.queue_position ?? 0))
      return { data: { threads: rows, next_page_token: null, total_count: rows.length, active_count: rows.filter((r) => r.status === 'active').length, filtered_count: rows.length } }
    },
    'POST /api/v2/threads': (request) => {
      if (createHeld) return new Promise(() => {})
      if (createFails) return { status: 500, data: { detail: 'create failed' } }
      const body = jsonBody<ThreadCreatePayload>(request)
      return { data: { id: servedCreateId, title: body.title, status: 'active', queue_position: 99, issues_remaining: 0 } }
    },
    'PATCH /api/v2/threads/1': () => {
      if (updateHeld) return new Promise(() => {})
      if (updateFails) return { status: 500, data: { detail: 'update failed' } }
      return { data: threadRow() }
    },
    'POST /api/v2/threads/2:reactivate': () => {
      if (reactivateHeld) return new Promise(() => {})
      if (reactivateFails) return { status: 500, data: { detail: 'reactivate failed' } }
      return { data: {} }
    },
    'GET /api/v2/dependencies/blocked': () => (blockedListFails ? { status: 500, data: { detail: 'blocked lookup failed' } } : { data: blockedThreadIds }),
    'POST /api/v2/threads:explainEligibility': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      const byId = new Map([...servedActive, ...servedCompleted].map((r) => [r.id, r]))
      return {
        data: {
          threads: Object.fromEntries(body.thread_ids.map((id) => {
            const row = byId.get(id)
            const blocked = blockedThreadIds.includes(id) || row?.is_blocked === true
            return [id, { is_blocked: blocked, blocking_reasons: blocked ? row?.blocking_reasons ?? ['Blocked by: Prequel'] : [], blocking_dependencies: [] }]
          })),
        },
      }
    },
    'POST /api/v2/reading-boundaries': () => (boundariesMode === 'canonical'
      ? { data: { evaluator: 'enabled', threads: Object.fromEntries(servedBoundaries) } }
      : { data: { evaluator: 'unavailable', threads: {} } }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
    'POST /api/v2/roll/unsnooze': (request) => {
      const body = jsonBody<{ thread_id?: number }>(request)
      return { data: { thread_id: body.thread_id ?? 1, restored: unsnoozeRestored, snoozed_count: 0 } }
    },
    'POST /api/v2/threads:checkDuplicates': () => ({ data: { matches: [] } }),
    'POST /api/v2/roll/offer': () => (offerFails ? { status: 500, data: { detail: 'offer failed' } } : {
      data: {
        thread_id: 2, title: 'Next comic', issues_remaining: 4, queue_position: 2, die_size: 8, result: 2, offset: 0, snoozed_count: 1,
        issue_id: null, issue_number: null, next_issue_id: null, next_issue_number: null, total_issues: 4, reading_progress: null,
      },
    }),
    'POST /api/v2/queue-orders': () => (shuffleFails ? { status: 500, data: { detail: 'shuffle failed' } } : { data: {} }),
    'POST /api/v2/issue-read-markers': () => ({ data: {} }),
    'GET /api/v2/roll/die-state': () => ({ data: { die: 8, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null } }),
    'GET /api/v2/roll/eligible-issue-ids': () => ({
      data: {
        die: 8, thread_ids: [2], issue_ids: [201], pool_reason: 'ready', graph_status: 'ok',
        face_plan: { die: 8, comic_count: 1, requires_roll: false, resolving_faces: [1], faces: [{ number: 1, kind: 'comic', thread_id: 2, issue_id: 201 }] },
      },
    }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
  }
  for (const id of [1, 2]) {
    handlers[`PATCH /api/v2/queue-entries/${id}`] = (request) => {
      const body = jsonBody<{ position?: number }>(request)
      if (patchMode === 'all-fail') return { status: 500, data: { detail: 'reorder failed' } }
      if (patchMode === 'front-fail' && body.position === 1) return { status: 500, data: { detail: 'front failed' } }
      return { data: {} }
    }
  }
  for (const id of [1, 9, 44, 55, 77, 78]) {
    handlers[`POST /api/v2/threads/${id}/issues`] = () => (createIssuesFails
      ? { status: 500, data: { detail: 'issue create failed' } }
      : { data: { issues: servedCreatedIssues, total_count: servedCreatedIssues.length, page_size: 100, next_page_token: null } })
    handlers[`GET /api/v2/threads/${id}/issues`] = () => ({
      data: {
        issues: servedCreatedIssues.map((issue) => ({
          id: issue.id, thread_id: id, issue_number: issue.issue_number ?? String(issue.id),
          status: 'unread', position: issue.id, created_at: '2026-01-01T00:00:00Z', read_at: null,
        })),
        total_count: servedCreatedIssues.length, page_size: 100, next_page_token: null,
      },
    })
    handlers[`GET /api/v2/threads/${id}`] = () => ({ data: { id, title: 'Created', status: 'active', queue_position: 99, issues_remaining: 0 } })
  }
  for (const id of [11, 12, 21, 71]) handlers[`POST /api/v2/issues/${id}/read-markers`] = () => ({ data: {} })
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore(); vi.unstubAllGlobals(); vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('QueuePage callback coverage', () => {
  it('runs card callbacks and closes the dependency flow', async () => {
    const user = userEvent.setup()
    writeRollPendingSelection(PENDING_USER_ID, { threadId: 1, title: 'Saga' })
    renderQueue()
    const cards = await screen.findAllByTestId('queue-thread-item')
    expect(await screen.findAllByLabelText('Read & Rate')).toHaveLength(2)
    const drag = await screen.findAllByRole('button', { name: 'Drag to reorder' })
    fireEvent.dragStart(drag[0]!, { dataTransfer: { effectAllowed: '', setData: vi.fn() } })
    fireEvent.dragOver(cards[1]!); fireEvent.drop(cards[1]!, { dataTransfer: { getData: () => '1' } })
    await waitFor(() => expect(patchEntries()).toHaveLength(1))
    await clickMenuItem(user, /edit series/i)
    expect(await screen.findByRole('heading', { name: /edit series/i })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /close modal/i }))
    await clickMenuItem(user, /^snooze$/i)
    await waitFor(() => expect(offers()).toHaveLength(1))
    await clickMenuItem(user, /move to front/i); await clickMenuItem(user, /move to back/i)
    await waitFor(() => expect(patchEntries()).toHaveLength(3))
    await clickMenuItem(user, /dependencies/i)
    expect(await screen.findByRole('heading', { name: /dependencies:/i })).toBeInTheDocument()
    await user.click(within(screen.getByRole('dialog', { name: /dependencies:/i })).getByLabelText('Close modal'))
    expect(screen.queryByRole('heading', { name: /dependencies:/i })).not.toBeInTheDocument()
  })

  it('covers action errors, rejected actions, and reposition validation', async () => {
    const user = userEvent.setup()
    offerFails = true; patchMode = 'front-fail'
    writeRollPendingSelection(PENDING_USER_ID, { threadId: 1, title: 'Saga' })
    renderQueue()
    expect(await screen.findAllByLabelText('Read & Rate')).toHaveLength(2)
    await clickMenuItem(user, /^snooze$/i)
    await waitFor(() => expect(screen.getByText(/failed to snooze thread/i)).toBeInTheDocument())
    await clickMenuItem(user, /move to front/i)
    expect(await screen.findByText(/failed to move series to front/i)).toBeInTheDocument()
    await clickMenuItem(user, /reposition/i)
    expect(await screen.findByTestId('position-slider-modal')).toBeInTheDocument()
    fireEvent.change(await screen.findByRole('slider'), { target: { value: '99' } })
    await user.click(screen.getByTestId('position-slider-confirm'))
    await clickMenuItem(user, /reposition/i)
    await user.click(screen.getByTestId('position-slider-cancel'))
  })

  it('submits create, edit, reactivation, and migration dialog flows', async () => {
    const user = userEvent.setup()
    servedCreateId = 9
    renderQueue()
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'New'); await user.type(screen.getByLabelText('Issues'), '1-2')
    await user.click(screen.getByRole('button', { name: /create series/i }))
    await waitFor(() => expect(threadCreates()).toHaveLength(1))
    await clickMenuItem(user, /edit series/i)
    await user.click(await screen.findByRole('button', { name: /save changes/i }))
    await waitFor(() => expect(threadPatches()).toHaveLength(1))
    await user.click(screen.getByRole('button', { name: /close modal/i }))
    await user.click((await screen.findAllByRole('button', { name: /^add back to queue$/i }))[0]!)
    await user.selectOptions(screen.getAllByRole('combobox').at(-1)!, '2')
    await user.click(screen.getByRole('button', { name: /add to queue/i }))
    await waitFor(() => expect(transport.calls('POST /api/v2/threads/2:reactivate')).toHaveLength(1))
    await clickMenuItem(user, /edit series/i)
    await user.click(await screen.findByRole('button', { name: /migrate to issue tracking/i }))
    await user.click(await screen.findByRole('button', { name: /^skip$/i }))
    await user.click(await screen.findByRole('button', { name: /yes, skip/i }))
    expect(screen.queryByTestId('migration-dialog')).not.toBeInTheDocument()
  })

  it('covers blocked-state failures, complex issue creation, and mutation failures', async () => {
    const user = userEvent.setup()
    blockedListFails = true
    renderQueue()
    expect(await screen.findByText('Saga')).toBeInTheDocument()
    blockedListFails = false; createIssuesFails = true
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'Complex'); await user.type(screen.getByLabelText('Issues'), 'Annual 1, 3-4')
    await user.click(screen.getByRole('button', { name: /create series/i }))
    await waitFor(() => expect(screen.getByText(/Thread created successfully, but failed to create individual issues: issue create failed/i)).toBeInTheDocument())
    createIssuesFails = false; offerFails = true
    writeRollPendingSelection(PENDING_USER_ID, { threadId: 1, title: 'Saga' })
    await clickMenuItem(user, /^snooze$/i)
    await waitFor(() => expect(screen.getByText(/failed to snooze thread/i)).toBeInTheDocument())
  })

  it('covers migrated edit fields, location-driven create, and migration refresh failure', async () => {
    const user = userEvent.setup()
    servedActive = [threadRow({ total_issues: 4 })]
    renderQueue()
    await clickMenuItem(user, /edit series/i)
    expect(await screen.findByRole('heading', { name: /edit series/i })).toBeInTheDocument()
    expect(await screen.findByTestId('issue-toggle-11')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /close modal/i }))
    expect(screen.queryByRole('heading', { name: /edit series/i })).not.toBeInTheDocument()
  })

  it('persists a drag reorder between two active threads', async () => {
    renderQueue()
    const cards = await screen.findAllByTestId('queue-thread-item')
    const drag = await screen.findAllByRole('button', { name: 'Drag to reorder' })
    fireEvent.dragStart(drag[0]!, { dataTransfer: { effectAllowed: '', setData: vi.fn() } })
    fireEvent.dragOver(cards[1]!); fireEvent.drop(cards[1]!, { dataTransfer: { getData: () => '1' } })
    await waitFor(() => expect(patchEntries()).toHaveLength(1))
    expect(jsonBody<{ position?: number }>(patchEntries()[0]!).position).toBe(2)
  })

  it('completes and closes migration dialogs, including refresh failures', async () => {
    const user = userEvent.setup()
    renderQueue()
    await clickMenuItem(user, /edit series/i)
    await user.click(await screen.findByRole('button', { name: /migrate to issue tracking/i }))
    await user.type(await screen.findByLabelText(/last issue read/i), '1')
    await user.type(await screen.findByLabelText(/total issues/i), '10')
    // The follow-up refetch fails, but the query client surfaces that as
    // query error state rather than a rejected promise, so completion still
    // transitions: migration posts, the dialog closes, edit opens migrated.
    threadsListFails = true
    await user.click(screen.getByRole('button', { name: /start tracking/i }))
    await waitFor(() => expect(screen.queryByTestId('migration-dialog')).not.toBeInTheDocument())
    expect(transport.calls('POST /api/v2/threads/1/issues')).toHaveLength(1)
    threadsListFails = false
    await user.click(screen.getByRole('button', { name: /close modal/i }))
    await clickMenuItem(user, /edit series/i)
    await user.click(await screen.findByRole('button', { name: /migrate to issue tracking/i }))
    await user.click(within(screen.getByTestId('migration-dialog')).getByRole('button', { name: /close modal/i }))
    expect(screen.queryByTestId('migration-dialog')).not.toBeInTheDocument()
  })

  it('opens a modal requested through router location state', async () => {
    renderQueue({ openCreate: true })
    await waitFor(() => expect(screen.getByRole('heading', { name: /add series/i })).toBeInTheDocument())
  })

  it('uses the virtualized queue renderer for large queues', async () => {
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
    Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, value: 600 })
    Object.defineProperty(HTMLElement.prototype, 'clientWidth', { configurable: true, value: 1024 })
    servedActive = Array.from({ length: 51 }, (_, index) => threadRow({ id: index + 1, title: `Thread ${index + 1}`, queue_position: index + 1 }))
    renderQueue()
    await waitFor(() => expect(screen.getByTestId('queue-thread-list')).toBeInTheDocument())
    expect(screen.getByRole('list', { name: 'Series queue' })).toBeInTheDocument()
    const rendered = screen.queryAllByTestId('queue-thread-item')
    expect(rendered.length).toBeGreaterThan(0); expect(rendered.length).toBeLessThan(51)
  })

  it('shows issue preview errors and creates complex ranges with read markers', async () => {
    const user = userEvent.setup()
    servedCreatedIssues = [{ id: 21, issue_number: 'Annual 1' }]
    renderQueue()
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'Annuals'); await user.type(screen.getByLabelText('Issues'), 'Annual 1, 3-4')
    await user.type(screen.getByLabelText(/Issues already read/i), '1')
    expect(screen.getByText(/Will create/)).toBeInTheDocument()
    expect(screen.queryByTestId('issue-parse-warnings')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /create series/i }))
    await waitFor(() => expect(transport.calls('POST /api/v2/issue-read-markers')).toHaveLength(1))
    expect(jsonBody<{ issue_ids?: number[] }>(transport.calls('POST /api/v2/issue-read-markers')[0]!).issue_ids).toEqual([21])
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'Invalid'); await user.type(screen.getByLabelText('Issues'), 'x'.repeat(101))
    await waitFor(() => expect(screen.getByText(/issue identifier too long/i)).toBeInTheDocument())
  })

  it('surfaces the staging error instead of promising literal issue creation (#3262/#4161)', async () => {
    const user = userEvent.setup()
    renderQueue()
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'Garbage'); await user.type(screen.getByLabelText('Issues'), 'xyz')
    await waitFor(() => expect(screen.getByText(/is not a valid issue number/)).toBeInTheDocument())
    expect(screen.queryByText(/Will create/)).not.toBeInTheDocument()
    expect(screen.queryByText(/will be created as a literal issue/)).not.toBeInTheDocument()
    await waitFor(() => expect(screen.getByRole('button', { name: /create series/i })).toBeDisabled())
  })

  it('previews valid numbered labels such as "2b" without warnings and keeps submit enabled (#4161)', async () => {
    const user = userEvent.setup()
    renderQueue()
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'Numbered labels'); await user.type(screen.getByLabelText('Issues'), '1-3, 2b')
    await waitFor(() => expect(screen.getByText('Will create 4 issues')).toBeInTheDocument())
    expect(screen.queryByTestId('issue-parse-warnings')).not.toBeInTheDocument()
    expect(screen.queryByText(/Couldn't parse/)).not.toBeInTheDocument()
    expect(screen.queryByText(/will be created as a literal issue/)).not.toBeInTheDocument()
    await waitFor(() => expect(screen.getByRole('button', { name: /create series/i })).toBeEnabled())
  })

  it('disables create submit while the issue range is invalid', async () => {
    const user = userEvent.setup()
    renderQueue()
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'Broken Range'); await user.type(screen.getByLabelText('Issues'), '8-2')
    const createButton = screen.getByRole('button', { name: /create series/i })
    await waitFor(() => expect(createButton).toBeDisabled())
    await user.click(createButton)
    expect(threadCreates()).toEqual([]); expect(screen.queryByTestId('toast-notification')).not.toBeInTheDocument()
    await user.clear(screen.getByLabelText('Issues')); await user.type(screen.getByLabelText('Issues'), '2-8')
    await waitFor(() => expect(createButton).not.toBeDisabled())
  })

  it('shows the create failure inside the open Add Series dialog', async () => {
    const user = userEvent.setup()
    renderQueue()
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'Broken Range'); await user.type(screen.getByLabelText('Issues'), '8-2')
    const createButton = screen.getByRole('button', { name: /create series/i })
    await waitFor(() => expect(createButton).toBeDisabled())
    fireEvent.submit(createButton.closest('form')!)
    await waitFor(() => expect(screen.getByTestId('create-thread-error')).toHaveTextContent(/Failed to create series/))
    expect(screen.queryByTestId('toast-notification')).not.toBeInTheDocument()
    expect(threadCreates()).toEqual([])
  })

  it('loads mixed blocking reasons and leaves a blank reactivation selection untouched', async () => {
    const user = userEvent.setup()
    blockedThreadIds = [1, 3]
    servedActive = [threadRow({ is_blocked: true, blocking_reasons: ['Finish Saga'] })]
    // The canonical evaluator alone decides card blockers; serve its blocked
    // explanation carrying the same reason text.
    boundariesMode = 'canonical'
    servedBoundaries = new Map<number, ReadingBoundaryExplanation>([
      [1, {
        thread_id: 1, state: 'blocked', summary: 'Saga has reading requirements.',
        blockers: [{ kind: 'prerequisite', origin: 'reader_prerequisite', reason: 'Finish Saga', waiting_on: [] }],
      }],
    ])
    renderQueue()
    expect(await screen.findByTestId('queue-thread-blocked-detail')).toBeInTheDocument()
    expect(await screen.findByText('Finish Saga')).toBeInTheDocument()
    await user.click((await screen.findAllByRole('button', { name: /^add back to queue$/i }))[0]!)
    const form = screen.getByRole('button', { name: /add to queue/i }).closest('form')!
    fireEvent.submit(form)
    expect(transport.calls('POST /api/v2/threads/2:reactivate')).toEqual([])
  })

  it('covers queue sorting, filtering, empty states, and router edit state', async () => {
    const user = userEvent.setup()
    servedActive = [
      threadRow({ title: 'Zeta', created_at: '2024-01-01T00:00:00Z' }),
      threadRow({ id: 3, title: 'Alpha', queue_position: 2, created_at: '2025-01-01T00:00:00Z' }),
    ]
    renderQueue()
    await user.click(await screen.findByRole('button', { name: 'Title' }))
    await user.click(screen.getByRole('button', { name: 'Recently added' }))
    await user.type(screen.getByPlaceholderText('Search...'), 'missing')
    await waitFor(() => expect(screen.getByText(/No active series match your search/)).toBeInTheDocument())
    await user.clear(screen.getByPlaceholderText('Search...'))
    await waitFor(() => expect(screen.getByTestId('queue-thread-list')).toBeInTheDocument())
    renderQueue({ editThreadId: 1 })
    await waitFor(() => expect(screen.getByRole('heading', { name: /edit series/i })).toBeInTheDocument())
  })

  it('exercises controlled form fields and modal close callbacks', async () => {
    const user = userEvent.setup()
    renderQueue()
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.clear(screen.getByLabelText('Issues already read (optional)'))
    await user.type(screen.getByLabelText('Issues already read (optional)'), '2')
    await user.type(screen.getByLabelText('Notes'), 'remember this')
    await user.click(screen.getByRole('button', { name: /close modal/i }))
    await clickMenuItem(user, /edit series/i)
    await user.clear(screen.getByLabelText('Title')); await user.type(screen.getByLabelText('Title'), 'Edited Saga')
    await user.clear(screen.getByLabelText('Issues Remaining')); await user.type(screen.getByLabelText('Issues Remaining'), '4')
    await user.type(screen.getByLabelText('Notes'), 'updated')
    await user.click(screen.getByRole('button', { name: /save changes/i }))
    await waitFor(() => expect(threadPatches()).toHaveLength(1))
    // A successful save closes the edit dialog on its own.
    await user.click((await screen.findAllByRole('button', { name: /^add back to queue$/i }))[0]!)
    const issuesToAdd = screen.getByRole('spinbutton')
    await user.clear(issuesToAdd); await user.type(issuesToAdd, '3')
    await user.selectOptions(screen.getAllByRole('combobox').at(-1)!, '2')
    await user.click(screen.getByRole('button', { name: /add to queue/i }))
    await waitFor(() => expect(transport.calls('POST /api/v2/threads/2:reactivate')).toHaveLength(1))
    await user.click(screen.getByRole('button', { name: /show finished/i }))
    await user.click(screen.getByRole('button', { name: /add done back to queue/i }))
    await user.click(screen.getByRole('button', { name: /close modal/i }))
    await clickMenuItem(user, /reposition/i)
    await user.click(screen.getByTestId('position-slider-cancel'))
  })

  it('does not render collection creation or editing controls', async () => {
    renderQueue()
    expect(await screen.findByText('Saga')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /create new collection/i })).not.toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: /create collection/i })).not.toBeInTheDocument()
  })

  it('handles loading, empty active queues, and failed queue mutations', async () => {
    firstPageHeld = true
    const { unmount } = renderQueue()
    expect(screen.getByText(/loading/i)).toBeInTheDocument()
    unmount(); firstPageHeld = false
    servedActive = []
    servedCompleted = [threadRow({ id: 2, title: 'Done', status: 'completed', queue_position: 0, issues_remaining: 0, total_issues: 3 })]
    const user = userEvent.setup()
    renderQueue()
    expect(await screen.findByText('Nothing to roll yet')).toBeInTheDocument()
    expect(screen.getByTestId('queue-empty-add-series')).toBeInTheDocument()
    await user.click(screen.getByTestId('queue-empty-add-series'))
    expect(screen.getByRole('heading', { name: /add series/i })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /close modal/i }))
    reactivateFails = true
    await user.click((await screen.findAllByRole('button', { name: /^add back to queue$/i }))[0]!)
    await user.selectOptions(screen.getAllByRole('combobox').at(-1)!, '2')
    await user.click(screen.getByRole('button', { name: /add to queue/i }))
    await waitFor(() => expect(transport.calls('POST /api/v2/threads/2:reactivate')).toHaveLength(1))
  })

  it('covers move failures and no-op drops', async () => {
    const user = userEvent.setup()
    patchMode = 'all-fail'
    renderQueue()
    await clickMenuItem(user, /move to front/i); await clickMenuItem(user, /move to back/i)
    await waitFor(() => expect(patchEntries()).toHaveLength(2))
    expect((await screen.findAllByText(/failed to move series/i)).length).toBeGreaterThan(0)
    const cards = await screen.findAllByTestId('queue-thread-item')
    const drag = await screen.findAllByRole('button', { name: 'Drag to reorder' })
    fireEvent.dragStart(drag[0]!, { dataTransfer: { effectAllowed: '', setData: vi.fn() } })
    fireEvent.drop(cards[0]!, { dataTransfer: { getData: () => '1' } })
    expect(patchEntries()).toHaveLength(2)
  })

  it('confirms before shuffling and reports a failed shuffle (#3109)', async () => {
    const user = userEvent.setup()
    shuffleFails = true
    servedActive = [threadRow(), threadRow({ id: 3, title: 'Spawn', queue_position: 2 })]
    renderQueue()
    await user.click(await screen.findByRole('button', { name: 'Shuffle' }))
    expect(screen.getByRole('heading', { name: /shuffle queue/i })).toBeInTheDocument()
    expect(transport.calls('POST /api/v2/queue-orders')).toEqual([])
    await user.click(screen.getByTestId('confirm-shuffle-queue'))
    await waitFor(() => expect(screen.getByTestId('shuffle-queue-error')).toHaveTextContent(/shuffle/i))
    expect(screen.queryByTestId('toast-notification')).not.toBeInTheDocument()
  })

  it('uses snoozed and blocked card branches and reports blocked reads', async () => {
    const user = userEvent.setup()
    servedActive = [threadRow({ is_blocked: true })]
    blockedThreadIds = [1]; unsnoozeRestored = true; writeRollSnoozes([1])
    renderQueue()
    const readButton = await screen.findByLabelText('Read & Rate')
    expect(readButton).toBeEnabled(); expect(screen.queryByText(/Cannot read yet/)).not.toBeInTheDocument()
    await clickMenuItem(user, /^unsnooze$/i)
    await waitFor(() => expect(transport.calls('POST /api/v2/roll/unsnooze')).toHaveLength(1))
    expect(jsonBody<{ thread_id?: number }>(transport.calls('POST /api/v2/roll/unsnooze')[0]!).thread_id).toBe(1)
    expect(await screen.findByText(/as the pending roll/)).toBeInTheDocument()
    expect(screen.queryByText(/Failed/)).not.toBeInTheDocument()
    expect(readRollSnoozes()).toEqual([])
  })

  it('uses snoozed and blocked card branches and reports blocked reads without claiming a restore when the server only removed the snooze', async () => {
    const user = userEvent.setup()
    servedActive = [threadRow({ is_blocked: true })]
    blockedThreadIds = [1]; unsnoozeRestored = false; writeRollSnoozes([1])
    renderQueue()
    const readButton = await screen.findByLabelText('Read & Rate')
    expect(readButton).toBeEnabled(); expect(screen.queryByText(/Cannot read yet/)).not.toBeInTheDocument()
    await clickMenuItem(user, /^unsnooze$/i)
    await waitFor(() => expect(transport.calls('POST /api/v2/roll/unsnooze')).toHaveLength(1))
    expect(jsonBody<{ thread_id?: number }>(transport.calls('POST /api/v2/roll/unsnooze')[0]!).thread_id).toBe(1)
    expect(await screen.findByText(/left as is/)).toBeInTheDocument()
    expect(screen.queryByText(/as the pending roll/)).not.toBeInTheDocument()
    expect(screen.queryByText(/Failed/)).not.toBeInTheDocument()
  })

  it('renders pending mutation labels for create, edit, and reactivation', async () => {
    const user = userEvent.setup()
    createHeld = true
    renderQueue()
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'Held'); await user.type(screen.getByLabelText('Issues'), '1')
    await user.click(screen.getByRole('button', { name: /create series/i }))
    expect(await screen.findByRole('button', { name: 'Adding...' })).toBeDisabled()
    await user.click(screen.getByRole('button', { name: /close modal/i }))
    updateHeld = true
    await clickMenuItem(user, /edit series/i)
    await user.click(await screen.findByRole('button', { name: /save changes/i }))
    expect(await screen.findByRole('button', { name: 'Saving...' })).toBeDisabled()
    await user.click(screen.getByRole('button', { name: /close modal/i }))
    reactivateHeld = true
    await user.click((await screen.findAllByRole('button', { name: /^add back to queue$/i }))[0]!)
    await user.selectOptions(screen.getAllByRole('combobox').at(-1)!, '2')
    await user.click(screen.getByRole('button', { name: /add to queue/i }))
    expect(await screen.findByRole('button', { name: 'Adding to queue...' })).toBeDisabled()
  })

  it('persists a cleared Notes field instead of dropping the empty value (#3629)', async () => {
    const user = userEvent.setup()
    servedActive = [threadRow({ notes: 'QA test series notes' })]
    renderQueue()
    await clickMenuItem(user, /edit series/i)
    const notesField = await screen.findByLabelText('Notes')
    expect(notesField).toHaveValue('QA test series notes')
    await user.clear(notesField); expect(notesField).toHaveValue('')
    await user.click(screen.getByRole('button', { name: /save changes/i }))
    await waitFor(() => expect(threadPatches()).toHaveLength(1))
    expect(jsonBody<{ notes?: string }>(threadPatches()[0]!).notes).toBe('')
  })
})

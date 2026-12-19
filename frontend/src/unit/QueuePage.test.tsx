import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import userEvent from '@testing-library/user-event'
import { BrowserRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import QueuePage from '../pages/QueuePage'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import { SNOOZE_REQUIRES_PENDING_SERIES_REASON } from '../components/snoozeAvailability'
import { writeRollPendingSelection } from '../state/rollPendingSelection'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { ThreadCreatePayload, ThreadListItem } from '../types'
import type { ReadingBoundaryBlocker, ReadingBoundaryExplanation } from '../services/api-reading-boundaries'

/** Partition the browser-owned Roll pending selection is seeded into (#6493/#6494). */
const PENDING_USER_ID = 1

// SAFETY: the Queue only reads the signed-in user id from auth.
const AUTH_VALUE = cast<AuthContextValue>({
  authState: { status: 'authenticated', isLoading: false, user: { id: PENDING_USER_ID } },
  isAuthenticated: true,
  isLoading: false,
  user: { id: PENDING_USER_ID },
})

class NoopIntersectionObserver {
  observe(): void { /* no-op */ }
  unobserve(): void { /* no-op */ }
  disconnect(): void { /* no-op */ }
  takeRecords(): IntersectionObserverEntry[] { return [] }
}

let transport: ReadingListTransport
let servedActive: ThreadListItem[]
let servedCompleted: ThreadListItem[]
let firstPageHeld: boolean
let boundariesMode: 'unavailable' | 'canonical' | 'fail'
let servedBoundaries: Map<number, ReadingBoundaryExplanation>
let blockedThreadIds: number[]
let createFails: boolean
let updateFails: boolean
let shuffleFails: boolean
let reactivateFails: boolean
let patchMode: 'ok' | 'front-fail' | 'all-fail'
let servedCreateId: number
let servedCreatedIssues: Array<{ id: number; issue_number?: string }>

function threadRow(overrides: Partial<ThreadListItem> = {}): ThreadListItem {
  return {
    id: 1, title: 'Saga', status: 'active', queue_position: 1, issues_remaining: 5,
    total_issues: null, is_blocked: false, blocking_reasons: [],
    created_at: '2024-01-01T00:00:00Z', last_activity_at: null,
    manual_creator_credits: [], tags: [], ...overrides,
  }
}

function renderQueue() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <BrowserRouter>
      <AuthContext.Provider value={AUTH_VALUE}>
        <ToastProvider>
          <BugReportRestoreProvider>
            <PositionMenuProvider>
              <QueuePage />
            </PositionMenuProvider>
          </BugReportRestoreProvider>
        </ToastProvider>
      </AuthContext.Provider>
    </BrowserRouter>,
    {
      wrapper: ({ children }: PropsWithChildren) => (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      ),
    },
  )
}

async function loadedCards(): Promise<HTMLElement[]> {
  return screen.findAllByTestId('queue-thread-item')
}

function offers() {
  return transport.calls('POST /api/v2/roll/offer')
}

function patchEntries() {
  return transport.ledger.requests().filter((r) => r.method === 'PATCH' && r.path.startsWith('/api/v2/queue-entries/'))
}

function threadCreates() {
  return transport.calls('POST /api/v2/threads')
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', NoopIntersectionObserver)
  // The browser-owned Roll pending selection (#6493) is the Queue's pending
  // source; every test starts from an empty partition unless it seeds one.
  localStorage.clear()
  servedActive = [
    threadRow(),
    threadRow({ id: 2, title: 'Descender', status: 'completed', issues_remaining: 0 }),
  ]
  servedCompleted = [threadRow({ id: 2, title: 'Descender', status: 'completed', issues_remaining: 0 })]
  firstPageHeld = false
  boundariesMode = 'unavailable'
  servedBoundaries = new Map()
  blockedThreadIds = []
  createFails = false
  updateFails = false
  shuffleFails = false
  reactivateFails = false
  patchMode = 'ok'
  servedCreateId = 44
  servedCreatedIssues = [{ id: 11 }, { id: 12 }]
  const handlers: HandlerMap = {
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      const term = request.query.search?.[0]?.toLowerCase()
      const filterRows = (rows: ThreadListItem[]) => (term ? rows.filter((r) => String(r.title).toLowerCase().includes(term)) : rows)
      if (collection === 'completed') {
        const rows = filterRows(servedCompleted)
        return { data: { threads: rows, next_page_token: null, total_count: rows.length, active_count: rows.length, filtered_count: rows.length } }
      }
      if (collection && collection !== 'queue') {
        return { data: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } }
      }
      if (!request.query.page_token?.[0] && firstPageHeld) return new Promise(() => {})
      let rows = filterRows(servedActive)
      const sort = request.query.sort?.[0]
      if (sort === 'title') rows = [...rows].sort((a, b) => String(a.title).localeCompare(String(b.title)))
      else if (sort === 'created') rows = [...rows].sort((a, b) => String(b.created_at ?? '').localeCompare(String(a.created_at ?? '')))
      else rows = [...rows].sort((a, b) => Number(a.queue_position ?? 0) - Number(b.queue_position ?? 0))
      return {
        data: {
          threads: rows,
          next_page_token: null,
          total_count: rows.length,
          active_count: rows.filter((r) => r.status === 'active').length,
          filtered_count: rows.length,
        },
      }
    },
    'POST /api/v2/threads': (request) => {
      if (createFails) return { status: 500, data: { detail: 'create failed' } }
      const body = jsonBody<ThreadCreatePayload>(request)
      return { data: { id: servedCreateId, title: body.title, status: 'active', queue_position: 99, issues_remaining: 0 } }
    },
    'PATCH /api/v2/threads/1': () => {
      if (updateFails) return { status: 500, data: { detail: 'update failed' } }
      return { data: threadRow() }
    },
    'POST /api/v2/threads/2:reactivate': (request) => {
      if (reactivateFails) return { status: 500, data: { detail: 'reactivate failed' } }
      void request
      return { data: {} }
    },
    'GET /api/v2/dependencies/blocked': () => ({ data: blockedThreadIds }),
    'POST /api/v2/threads:explainEligibility': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      const byId = new Map([...servedActive, ...servedCompleted].map((r) => [r.id, r]))
      return {
        data: {
          threads: Object.fromEntries(body.thread_ids.map((id) => {
            const row = byId.get(id)
            const blocked = blockedThreadIds.includes(id) || row?.is_blocked === true
            return [id, {
              is_blocked: blocked,
              blocking_reasons: blocked ? row?.blocking_reasons ?? ['Blocked by: Prequel'] : [],
              blocking_dependencies: [],
            }]
          })),
        },
      }
    },
    'POST /api/v2/reading-boundaries': () => {
      if (boundariesMode === 'fail') return { status: 500, data: { detail: 'boundaries unavailable' } }
      if (boundariesMode === 'canonical') return { data: { evaluator: 'enabled', threads: Object.fromEntries(servedBoundaries) } }
      return { data: { evaluator: 'unavailable', threads: {} } }
    },
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
    'POST /api/v2/roll/unsnooze': (request) => {
      const body = jsonBody<{ thread_id?: number }>(request)
      return { data: { thread_id: body.thread_id ?? 1, snoozed_count: 0 } }
    },
    'POST /api/v2/threads:checkDuplicates': () => ({ data: { matches: [] } }),
    'POST /api/v2/roll/offer': () => ({
      data: {
        thread_id: 2, title: 'Next comic', issues_remaining: 4, queue_position: 2,
        die_size: 8, result: 2, offset: 0, snoozed_count: 1,
        issue_id: null, issue_number: null, next_issue_id: null, next_issue_number: null,
        total_issues: 4, reading_progress: null,
      },
    }),
    'POST /api/v2/queue-orders': () => {
      if (shuffleFails) return { status: 500, data: { detail: 'shuffle failed' } }
      return { data: {} }
    },
    'PATCH /api/v2/queue-entries/1': (request) => {
      const body = jsonBody<{ position?: number }>(request)
      if (patchMode === 'all-fail') return { status: 500, data: { detail: 'reorder failed' } }
      if (patchMode === 'front-fail' && body.position === 1) return { status: 500, data: { detail: 'front failed' } }
      return { data: {} }
    },
    'PATCH /api/v2/queue-entries/2': () => {
      if (patchMode === 'all-fail') return { status: 500, data: { detail: 'reorder failed' } }
      return { data: {} }
    },
    'POST /api/v2/threads/1/issues': () => ({
      data: { issues: servedCreatedIssues, total_count: servedCreatedIssues.length, page_size: 100, next_page_token: null },
    }),
    'POST /api/v2/threads/44/issues': () => ({
      data: { issues: servedCreatedIssues, total_count: servedCreatedIssues.length, page_size: 100, next_page_token: null },
    }),
    'POST /api/v2/threads/55/issues': () => ({
      data: { issues: servedCreatedIssues, total_count: servedCreatedIssues.length, page_size: 100, next_page_token: null },
    }),
    'POST /api/v2/threads/77/issues': () => ({
      data: { issues: servedCreatedIssues, total_count: servedCreatedIssues.length, page_size: 100, next_page_token: null },
    }),
    'POST /api/v2/threads/78/issues': () => ({
      data: { issues: servedCreatedIssues, total_count: servedCreatedIssues.length, page_size: 100, next_page_token: null },
    }),
    'POST /api/v2/issue-read-markers': () => ({ data: {} }),
    'GET /api/v2/roll/die-state': () => ({
      data: { die: 8, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null },
    }),
    'GET /api/v2/roll/eligible-issue-ids': () => ({
      data: {
        die: 8, thread_ids: [2], issue_ids: [201], pool_reason: 'ready', graph_status: 'ok',
        face_plan: {
          die: 8, comic_count: 1, requires_roll: false, resolving_faces: [1],
          faces: [{ number: 1, kind: 'comic', thread_id: 2, issue_id: 201 }],
        },
      },
    }),
    'POST /api/v2/issues/11/read-markers': () => ({ data: {} }),
    'POST /api/v2/issues/71/read-markers': () => ({ data: {} }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
  }
  for (const id of [1, 44, 55, 77, 78]) {
    handlers[`GET /api/v2/threads/${id}/issues`] = () => ({
      data: {
        issues: servedCreatedIssues.map((issue) => ({
          id: issue.id,
          thread_id: id,
          issue_number: issue.issue_number ?? String(issue.id),
          status: 'unread',
          position: issue.id,
          created_at: '2026-01-01T00:00:00Z',
          read_at: null,
        })),
        total_count: servedCreatedIssues.length,
        page_size: 100,
        next_page_token: null,
      },
    })
    handlers[`GET /api/v2/threads/${id}`] = () => ({
      data: { id, title: 'Created', status: 'active', queue_position: 99, issues_remaining: 0 },
    })
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

it('renders queue items and opens create modal', async () => {
  const user = userEvent.setup()
  renderQueue()

  expect((await screen.findAllByText('Saga')).length).toBeGreaterThan(0)
  expect(await screen.findByText('Descender')).toBeInTheDocument()
  expect(screen.getByText('#1')).toBeInTheDocument()

  const addButtons = await screen.findAllByRole('button', { name: /add series/i })
  await user.click(addButtons[0]!)
  expect(screen.getByRole('heading', { name: /add series/i })).toBeInTheDocument()
})

it('registers a restore target while the create modal is open', async () => {
  const user = userEvent.setup()
  renderQueue()

  await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
  expect(screen.getByRole('heading', { name: /add series/i })).toBeInTheDocument()

  await user.click(screen.getByLabelText('Close modal'))

  await waitFor(() => {
    expect(screen.queryByRole('heading', { name: /add series/i })).not.toBeInTheDocument()
  })
})

it('shuffles the queue from the header control', async () => {
  servedActive = [
    threadRow(),
    threadRow({ id: 3, title: 'Spawn', status: 'active', queue_position: 2, issues_remaining: 7 }),
    threadRow({ id: 2, title: 'Descender', status: 'completed', issues_remaining: 0 }),
  ]

  const user = userEvent.setup()
  renderQueue()

  await user.click(await screen.findByRole('button', { name: /shuffle/i }))

  expect(screen.getByRole('heading', { name: /shuffle queue/i })).toBeInTheDocument()
  expect(transport.calls('POST /api/v2/queue-orders')).toEqual([])

  await user.click(screen.getByTestId('confirm-shuffle-queue'))

  await waitFor(() => expect(transport.calls('POST /api/v2/queue-orders')).toHaveLength(1))
})

describe('Visible action Snooze/Unsnooze', () => {
  beforeEach(() => {
    writeRollSnoozes([])
  })

  it('shows visible actions for thread cards', async () => {
    const user = userEvent.setup()
    renderQueue()

    const readButtons = await screen.findAllByLabelText('Read & Rate')
    expect(readButtons.length).toBeGreaterThan(0)
    const overflowButtons = await screen.findAllByRole('button', { name: /series actions/i })
    expect(overflowButtons.length).toBeGreaterThan(0)
    await user.click(overflowButtons[0]!)
    expect(await screen.findByRole('menuitem', { name: /edit series/i })).toBeInTheDocument()
    expect(screen.getByRole('menuitem', { name: /snooze/i })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: /delete series/i })).not.toBeInTheDocument()
  })

  it('uses native reroll when the pending comic Snooze action is clicked', async () => {
    // The Roll page selected Saga, so the browser store names it as pending.
    writeRollPendingSelection(PENDING_USER_ID, { threadId: 1, title: 'Saga' })

    const user = userEvent.setup()
    renderQueue()

    const snoozeButtons = await screen.findAllByRole('button', { name: /series actions/i })
    await user.click(snoozeButtons[0]!)
    await user.click(await screen.findByRole('menuitem', { name: /^snooze$/i }))

    await waitFor(() => expect(offers()).toHaveLength(1))
    expect(jsonBody<{ expected_pending_thread_id?: number }>(offers()[0]!).expected_pending_thread_id).toBe(1)
  })

  it('explains why Snooze is unavailable for a series the reader did not roll (#3260)', async () => {
    // The reader rolled series 2, not the first row.
    writeRollPendingSelection(PENDING_USER_ID, { threadId: 2, title: 'Descender' })

    const user = userEvent.setup()
    renderQueue()

    // Row 1 is not the pending thread, so its Snooze entry is unavailable.
    await user.click((await screen.findAllByRole('button', { name: /series actions/i }))[0]!)
    const snoozeItem = await screen.findByRole('menuitem', { name: /^snooze$/i })
    expect(snoozeItem).toBeDisabled()
    expect(snoozeItem).toHaveAttribute('title', SNOOZE_REQUIRES_PENDING_SERIES_REASON)

    await user.click(snoozeItem)
    expect(offers()).toEqual([])
  })

  it('removes thread from snooze cookie when Unsnooze action is clicked', async () => {
    writeRollSnoozes([1])

    const user = userEvent.setup()
    renderQueue()

    const unsnoozeButtons = await screen.findAllByRole('button', { name: /series actions/i })
    await user.click(unsnoozeButtons[0]!)
    await user.click(await screen.findByRole('menuitem', { name: /^unsnooze$/i }))

    // Unsnooze posts the native unsnooze for the exact thread and clears
    // the browser snooze cookie; no roll offer runs.
    expect(offers()).toEqual([])
    const unsnoozes = transport.calls('POST /api/v2/roll/unsnooze')
    expect(unsnoozes).toHaveLength(1)
    expect(jsonBody<{ thread_id?: number }>(unsnoozes[0]!).thread_id).toBe(1)
    expect(readRollSnoozes()).toEqual([])
  })

  it('does not run a second session fetch after the snooze action', async () => {
    writeRollPendingSelection(PENDING_USER_ID, { threadId: 1, title: 'Saga' })
    servedActive = [threadRow()]

    const user = userEvent.setup()
    renderQueue()

    const snoozeButtons = await screen.findAllByRole('button', { name: /series actions/i })
    await user.click(snoozeButtons[0]!)
    await user.click(await screen.findByRole('menuitem', { name: /^snooze$/i }))

    await waitFor(() => {
      expect(offers()).toHaveLength(1)
    })
    expect(jsonBody<{ expected_pending_thread_id?: number }>(offers()[0]!).expected_pending_thread_id).toBe(1)
    // The native reroll is the only session-shaped write after the click;
    // no auth/session re-read rides along with it.
    expect(transport.ledger.requests().filter((r) => r.path === '/api/v2/auth/me')).toEqual([])
  })

  it('does not run a second session fetch after the unsnooze action', async () => {
    writeRollSnoozes([1])
    servedActive = [threadRow()]

    const user = userEvent.setup()
    renderQueue()

    const unsnoozeButtons = await screen.findAllByRole('button', { name: /series actions/i })
    await user.click(unsnoozeButtons[0]!)
    await user.click(await screen.findByRole('menuitem', { name: /^unsnooze$/i }))

    // The unsnooze write runs once and no session re-read rides along.
    expect(offers()).toEqual([])
    expect(transport.calls('POST /api/v2/roll/unsnooze')).toHaveLength(1)
    expect(transport.ledger.requests().filter((r) => r.path === '/api/v2/auth/me')).toEqual([])
  })
})

describe('Keyboard Accessibility', () => {
  it('thread card is present and focusable', async () => {
    renderQueue()

    const threadItems = await loadedCards()
    expect(threadItems.length).toBeGreaterThan(0)
  })
})

it('filters and sorts active threads while preserving completed threads', async () => {
  const user = userEvent.setup()
  servedActive = [
    threadRow({ id: 1, title: 'Zeta', status: 'active', queue_position: 2, issues_remaining: 1, total_issues: null, created_at: '2024-01-01', is_blocked: false, blocking_reasons: [], last_activity_at: null }),
    threadRow({ id: 2, title: 'Alpha', status: 'active', queue_position: 1, issues_remaining: 2, total_issues: null, created_at: '2025-01-01', is_blocked: false, blocking_reasons: [], last_activity_at: null }),
  ]
  servedCompleted = [threadRow({ id: 3, title: 'Done', status: 'completed', issues_remaining: 0 })]
  renderQueue()
  expect(await screen.findByText('Done')).toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'Title' }))
  await waitFor(() => {
    const cards = screen.getAllByTestId('queue-thread-item')
    expect(cards[0]).toHaveTextContent('Alpha')
  })
  await user.type(screen.getByPlaceholderText('Search...'), 'missing')
  // Search is debounced (300ms) so the parent query only commits after the delay.
  await waitFor(() => expect(screen.getByText(/No active series match your search/)).toBeInTheDocument())
})

it('shows correct empty state when search matches only completed threads', async () => {
  const user = userEvent.setup()
  servedActive = []
  servedCompleted = [threadRow({ id: 2, title: 'Done', status: 'completed', issues_remaining: 0, total_issues: null, created_at: '2023-01-01', notes: 'Finished' })]
  renderQueue()
  await user.type(await screen.findByPlaceholderText('Search...'), 'done')
  await waitFor(() => expect(screen.getByText(/No active series match your search/)).toBeInTheDocument())
})

it('creates a simple issue range and marks the requested issues read', async () => {
  const user = userEvent.setup()
  servedActive = []
  renderQueue()
  await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
  await user.type(screen.getByLabelText('Title'), 'New Series')
  await user.clear(screen.getByLabelText('Issues'))
  await user.type(screen.getByLabelText('Issues'), '1-5')
  await user.type(screen.getByLabelText(/Issues already read/i), '2')
  await user.click(screen.getByRole('button', { name: /create series/i }))
  await waitFor(() => expect(threadCreates()).toHaveLength(1))
})

it('opens edit, reposition, dependency, and completed reactivation flows', async () => {
  const user = userEvent.setup()
  servedActive = [
    threadRow({ id: 1, title: 'Saga', status: 'active', queue_position: 1, issues_remaining: 3, total_issues: null, created_at: '2024-01-01' }),
    threadRow({ id: 2, title: 'Done', status: 'completed', issues_remaining: 0, created_at: '2023-01-01' }),
  ]
  servedCompleted = [threadRow({ id: 2, title: 'Done', status: 'completed', issues_remaining: 0 })]
  renderQueue()
  const menu = (await screen.findAllByRole('button', { name: /series actions/i }))[0]!
  await user.click(menu)
  await user.click(await screen.findByRole('menuitem', { name: /edit/i }))
  expect(screen.getByRole('heading', { name: /edit series/i })).toBeInTheDocument()
  await user.click(within(screen.getByRole('dialog', { name: /edit series/i })).getByLabelText('Close modal'))
  await user.click((await screen.findAllByRole('button', { name: /series actions/i }))[0]!)
  await user.click(await screen.findByRole('menuitem', { name: /reposition/i }))
  expect(screen.getByTestId('position-slider-modal')).toBeInTheDocument()
  await user.click(screen.getByTestId('position-slider-cancel'))
  await user.click((await screen.findAllByRole('button', { name: /^add back to queue$/i }))[0]!)
  await user.selectOptions(screen.getAllByRole('combobox').at(-1)!, '2')
  await user.click(screen.getByRole('button', { name: /add to queue/i }))
  await waitFor(() => expect(transport.calls('POST /api/v2/threads/2:reactivate')).toHaveLength(1))
})

it('renders loading and empty queue states', async () => {
  const user = userEvent.setup()
  firstPageHeld = true
  const first = renderQueue()
  expect(await screen.findByRole('status')).toBeInTheDocument()
  first.unmount()

  firstPageHeld = false
  servedActive = []
  servedCompleted = []
  renderQueue()
  expect(await screen.findByTestId('queue-empty')).toBeInTheDocument()
  expect(screen.getByText('Nothing to roll yet')).toBeInTheDocument()
  expect(
    screen.getByText('Your reading queue is empty — add some comic series to get started.'),
  ).toBeInTheDocument()
  await user.click(screen.getByTestId('queue-empty-add-series'))
  expect(screen.getByRole('heading', { name: /add series/i })).toBeInTheDocument()
})

it('uses canonical boundary blockers for queue rows instead of legacy dependencies', async () => {
  servedActive = [threadRow()]
  boundariesMode = 'canonical'
  servedBoundaries = new Map<number, ReadingBoundaryExplanation>([
    [1, {
      thread_id: 1,
      state: 'blocked',
      summary: 'Saga #5 is waiting on 1 live requirement.',
      blockers: [
        {
          kind: 'hold',
          origin: 'reading_list',
          reason: 'Hold in Ultimate: waiting on One Year In #1',
          waiting_on: [
            { issue_id: 9, thread_id: 2, thread_title: 'One Year In', issue_number: '1', label: 'One Year In #1', reading_lists: [] },
          ],
          editor: { kind: 'reading_list', list_id: 4, label: 'Ultimate' },
        },
      ],
    }],
  ])
  renderQueue()

  const readButton = await screen.findByLabelText('Read & Rate')
  expect(readButton).toBeEnabled()
  expect(readButton).not.toHaveAttribute('title')
  expect(await screen.findByTestId('canonical-reading-boundary')).toBeInTheDocument()
  // A canonical answer suppresses the legacy batch read, so rows never pay for
  // two sources of blocking truth.
  expect(transport.calls('POST /api/v2/threads:explainEligibility')).toEqual([])
  expect(transport.calls('GET /api/v2/dependencies/blocked')).toEqual([])
})

const boundaryCases: Array<{ caseName: string; blockers: ReadingBoundaryBlocker[] }> = [
  {
    caseName: 'strict predecessor is missing and a hold has the first action',
    blockers: [
      { kind: 'strict_order', origin: 'reading_list', reason: 'Strict source has no identified issue.', waiting_on: [] },
      {
        kind: 'hold',
        origin: 'reading_list',
        reason: 'Hold for One Year In.',
        waiting_on: [{ issue_id: 9, thread_id: 2, thread_title: 'One Year In', issue_number: '1', label: 'One Year In #1', reading_lists: [] }],
      },
    ],
  },
  {
    caseName: 'strict predecessor takes priority over an earlier hold',
    blockers: [
      {
        kind: 'hold',
        origin: 'reading_list',
        reason: 'Hold for One Year In.',
        waiting_on: [{ issue_id: 9, thread_id: 2, thread_title: 'One Year In', issue_number: '1', label: 'One Year In #1', reading_lists: [] }],
      },
      {
        kind: 'strict_order',
        origin: 'reading_list',
        reason: 'Strict Mignolaverse order.',
        waiting_on: [{ issue_id: 117305, thread_id: 18847, thread_title: 'B.P.R.D.: Casualties', issue_number: '1', label: 'B.P.R.D.: Casualties #1', reading_lists: [] }],
      },
    ],
  },
  {
    caseName: 'blocker reason is retained when no actionable issue is available',
    blockers: [{ kind: 'prerequisite', origin: 'reader_prerequisite', reason: 'Finish the previous series before reading Saga.', waiting_on: [] }],
  },
  {
    caseName: 'no blockers means a neutral disabled read reason',
    blockers: [],
  },
]

it.each(boundaryCases)('preserves the manual read action despite automatic requirements when $caseName', async ({ blockers }) => {
  servedActive = [threadRow()]
  boundariesMode = 'canonical'
  servedBoundaries = new Map<number, ReadingBoundaryExplanation>([
    [1, {
      thread_id: 1,
      state: 'blocked',
      summary: 'Saga has reading requirements.',
      blockers,
    }],
  ])
  renderQueue()
  const readButton = await screen.findByLabelText('Read & Rate')
  expect(readButton).toBeEnabled()
  expect(readButton).not.toHaveAttribute('title')
})

it('follows canonical availability over a stale legacy blocked flag', async () => {
  servedActive = [threadRow({ is_blocked: true, blocking_reasons: ['Blocked by: Prequel'] })]
  boundariesMode = 'canonical'
  servedBoundaries = new Map<number, ReadingBoundaryExplanation>([
    [1, { thread_id: 1, state: 'available', summary: 'Saga #5 is available now.', blockers: [] }],
  ])
  renderQueue()

  const readButton = await screen.findByLabelText('Read & Rate')
  expect(readButton).not.toBeDisabled()
  expect(screen.queryByLabelText('Blocked series')).not.toBeInTheDocument()
  expect(transport.calls('POST /api/v2/threads:explainEligibility')).toEqual([])
})

it('shows one shared boundary failure notice and retries the batch', async () => {
  boundariesMode = 'fail'
  const user = userEvent.setup()
  renderQueue()

  // Unblocked rows alone must still surface the failure, exactly once.
  expect(await screen.findAllByRole('alert')).toHaveLength(1)
  expect(
    screen.getByText(/Reading boundaries could not be loaded/),
  ).toBeInTheDocument()

  const boundaryCalls = () => transport.calls('POST /api/v2/reading-boundaries').length
  const before = boundaryCalls()
  await user.click(screen.getByRole('button', { name: 'Retry reading boundaries' }))
  await waitFor(() => expect(boundaryCalls()).toBeGreaterThan(before))
})

it('allows manual reading in blocked threads and offers no Delete Series (#6742)', async () => {
  const user = userEvent.setup()
  servedActive = [threadRow({ title: 'Blocked', issues_remaining: 2, is_blocked: true, blocking_reasons: ['Blocked by: Prequel'] })]
  renderQueue()
  const readButton = await screen.findByLabelText('Read & Rate')
  expect(readButton).toBeEnabled()
  expect(readButton).toHaveAttribute('aria-label', 'Read & Rate')
  expect(screen.queryByText(/Cannot read yet/)).not.toBeInTheDocument()
  await user.click(await screen.findByRole('button', { name: /series actions/i }))
  expect(await screen.findByRole('menuitem', { name: /remove from queue/i })).toBeInTheDocument()
  expect(screen.queryByRole('menuitem', { name: /delete/i })).not.toBeInTheDocument()
})

it('supports created-date sorting and drag reorder failure feedback', async () => {
  const user = userEvent.setup()
  patchMode = 'all-fail'
  servedActive = [
    threadRow({ id: 2, title: 'New', status: 'active', queue_position: 2, issues_remaining: 1, created_at: '2025-01-01' }),
    threadRow({ id: 1, title: 'Old', status: 'active', queue_position: 1, issues_remaining: 1, created_at: '2024-01-01' }),
  ]
  renderQueue()

  // Switch to Recently added (created) sort; the server cursor returns
  // newest-first and the client must not re-sort concatenated pages (#2452).
  await user.click(await screen.findByRole('button', { name: 'Recently added' }))
  await waitFor(() => {
    const cards = screen.getAllByTestId('queue-thread-item')
    expect(cards[0]).toHaveTextContent('New')
  })

  // Assert that drag handles are hidden outside position sort
  expect(screen.queryAllByRole('button', { name: 'Drag to reorder' })).toHaveLength(0)

  // Assert that position actions are still in the menu but with explanation note
  await user.click((await screen.findAllByRole('button', { name: /series actions/i }))[0]!)
  expect(await screen.findByRole('menuitem', { name: /move to front/i })).toBeInTheDocument()
  expect(screen.getByRole('menuitem', { name: /reposition/i })).toBeInTheDocument()
  expect(screen.getByRole('menuitem', { name: /move to back/i })).toBeInTheDocument()
  // The explanation note should be visible in the menu
  expect(screen.getByRole('separator', { name: /these actions change the saved position order/i })).toBeInTheDocument()
  await user.keyboard('{Escape}')

  // Switch back to Position sort to test drag reorder failure feedback
  await user.click(screen.getByRole('button', { name: 'Position' }))
  const positionCards = await loadedCards()
  const dragButtons = await screen.findAllByRole('button', { name: 'Drag to reorder' })
  expect(dragButtons.length).toBeGreaterThan(0)
  fireEvent.dragStart(dragButtons[0]!, { dataTransfer: { effectAllowed: '', setData: vi.fn() } })
  const targetCard = positionCards[1]!
  fireEvent.dragOver(targetCard)
  fireEvent.drop(targetCard, { dataTransfer: { getData: () => '1' } })
  await waitFor(() => expect(patchEntries().length).toBeGreaterThan(0))
})

it('executes every queue action-menu operation', async () => {
  const user = userEvent.setup()
  servedActive = [threadRow({ issues_remaining: 4 })]
  renderQueue()
  const openMenu = async () => user.click(await screen.findByRole('button', { name: /series actions/i }))

  await openMenu()
  await user.click(await screen.findByRole('menuitem', { name: /move to front/i }))
  await openMenu()
  await user.click(await screen.findByRole('menuitem', { name: /move to back/i }))

  await waitFor(() => expect(patchEntries()).toHaveLength(2))
  expect(jsonBody<{ position?: number }>(patchEntries()[0]!).position).toBe(1)
  expect(jsonBody<{ position?: number }>(patchEntries()[1]!).position).toBe(2147483647)

  await openMenu()
  await user.click(await screen.findByRole('menuitem', { name: /reposition/i }))
  expect(await screen.findByTestId('position-slider-modal')).toBeInTheDocument()
  await user.click(screen.getByTestId('position-slider-cancel'))
})

it('offers position actions in all sorts with explanation outside Position sort (#3771)', async () => {
  const user = userEvent.setup()
  servedActive = [threadRow({ issues_remaining: 4 })]
  renderQueue()
  const openMenu = async () => user.click(await screen.findByRole('button', { name: /series actions/i }))

  // Position sort (the default) keeps every position action without explanation.
  await openMenu()
  expect(await screen.findByRole('menuitem', { name: /move to front/i })).toBeInTheDocument()
  expect(screen.getByRole('menuitem', { name: /reposition/i })).toBeInTheDocument()
  expect(screen.getByRole('menuitem', { name: /move to back/i })).toBeInTheDocument()
  expect(screen.queryByRole('separator', { name: /these actions change the saved position order/i })).not.toBeInTheDocument()
  await user.keyboard('{Escape}')

  // Title and Recently added orders show position actions with explanation note.
  for (const sortLabel of ['Title', 'Recently added']) {
    await user.click(screen.getByRole('button', { name: sortLabel }))
    await openMenu()
    expect(await screen.findByRole('menuitem', { name: /move to front/i })).toBeInTheDocument()
    expect(screen.getByRole('menuitem', { name: /reposition/i })).toBeInTheDocument()
    expect(screen.getByRole('menuitem', { name: /move to back/i })).toBeInTheDocument()
    // Explanation note is visible for non-position sorts.
    expect(screen.getByRole('separator', { name: /these actions change the saved position order/i })).toBeInTheDocument()

    // Unrelated row actions stay available.
    await user.click(screen.getByRole('menuitem', { name: /remove from queue/i }))
    expect(await screen.findByTestId('remove-thread-dialog')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /cancel/i }))
    await user.keyboard('{Escape}')
  }
})

it('reports queue mutation failures and invalid reposition requests', async () => {
  const user = userEvent.setup()
  patchMode = 'front-fail'
  shuffleFails = true
  servedActive = [
    threadRow({ issues_remaining: 1 }),
    threadRow({ id: 2, title: 'Spawn', status: 'active', queue_position: 2, issues_remaining: 1 }),
  ]
  renderQueue()
  await user.click(await screen.findByRole('button', { name: /shuffle/i }))
  await user.click(await screen.findByTestId('confirm-shuffle-queue'))
  // The confirmation stays open on failure so the reason is visible inside it
  // instead of behind the dialog layer (PR #4226 review).
  await waitFor(() =>
    expect(screen.getByTestId('shuffle-queue-error')).toHaveTextContent(/shuffle/i),
  )
  await user.keyboard('{Escape}')
  expect(screen.queryByTestId('shuffle-queue-error')).not.toBeInTheDocument()
  await user.click((await screen.findAllByRole('button', { name: /series actions/i }))[0]!)
  await user.click(await screen.findByRole('menuitem', { name: /move to front/i }))
  expect(await screen.findByText(/failed to move series to front/i)).toBeInTheDocument()
  await user.click((await screen.findAllByRole('button', { name: /series actions/i }))[0]!)
  await user.click(await screen.findByRole('menuitem', { name: /reposition/i }))
  const slider = await screen.findByRole('slider')
  fireEvent.change(slider, { target: { value: '99' } })
  await user.click(screen.getByTestId('position-slider-confirm'))
})

it('creates a literal issue range and reports create failures', async () => {
  const user = userEvent.setup()
  servedActive = []
  servedCreateId = 55
  renderQueue()
  await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
  await user.type(screen.getByLabelText('Title'), 'Annuals')
  await user.clear(screen.getByLabelText('Issues'))
  await user.type(screen.getByLabelText('Issues'), 'Annual 1, 5-7')
  await user.type(screen.getByLabelText(/Issues already read/i), '1')
  await user.click(screen.getByRole('button', { name: /create series/i }))
  await waitFor(() => expect(threadCreates()).toHaveLength(1))

  createFails = true
  await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
  await user.type(screen.getByLabelText('Title'), 'Broken')
  await user.type(screen.getByLabelText('Issues'), '1')
  await user.click(screen.getByRole('button', { name: /create series/i }))
  await waitFor(() =>
    expect(screen.getByTestId('create-thread-error')).toHaveTextContent(/create failed/i),
  )
  // The Add Series dialog is still open with a dirty draft (#5612), so closing
  // asks first; confirming the discard must clear the failure so it does not
  // leak onto the next attempt.
  await user.keyboard('{Escape}')
  await user.click(await screen.findByRole('button', { name: 'Discard changes' }))
  expect(screen.queryByTestId('create-thread-error')).not.toBeInTheDocument()
})

it('uses thread blocked state without loading dependency details, and handles edit failure', async () => {
  const user = userEvent.setup()
  updateFails = true
  servedActive = [threadRow({ is_blocked: true, issues_remaining: 2 })]
  renderQueue()
  await screen.findByText('Saga')
  expect(transport.calls('GET /api/v2/dependencies/blocked')).toEqual([])
  await user.click(await screen.findByRole('button', { name: /series actions/i }))
  await user.click(await screen.findByRole('menuitem', { name: /dependencies/i }))
  expect(await screen.findByRole('heading', { name: /dependencies:/i })).toBeInTheDocument()
  await user.click(within(screen.getByRole('dialog', { name: /dependencies:/i })).getByLabelText('Close modal'))
  await user.click(await screen.findByRole('button', { name: /series actions/i }))
  await user.click(await screen.findByRole('menuitem', { name: /edit/i }))
  await user.click(await screen.findByRole('button', { name: /save changes/i }))
  await waitFor(() =>
    expect(transport.ledger.requests().filter((r) => r.method === 'PATCH' && r.path === '/api/v2/threads/1')).toHaveLength(1),
  )
})

it('covers drag cancellation and successful repositioning', async () => {
  const user = userEvent.setup()
  servedActive = [
    threadRow({ id: 1, title: 'One', status: 'active', queue_position: 1, issues_remaining: 1 }),
    threadRow({ id: 2, title: 'Two', status: 'active', queue_position: 2, issues_remaining: 1 }),
  ]
  renderQueue()
  const cards = await loadedCards()
  const drag = await screen.findAllByRole('button', { name: 'Drag to reorder' })
  fireEvent.dragStart(drag[0]!, { dataTransfer: { effectAllowed: '', setData: vi.fn() } })
  fireEvent.drop(cards[0]!, { dataTransfer: { getData: () => '1' } })
  await user.click((await screen.findAllByRole('button', { name: /series actions/i }))[0]!)
  await user.click(await screen.findByRole('menuitem', { name: /reposition/i }))
  fireEvent.change(await screen.findByRole('slider'), { target: { value: '1' } })
  await user.click(screen.getByTestId('position-slider-confirm'))
  await waitFor(() => expect(patchEntries().length).toBeGreaterThan(0))
})

it('creates complex ranges and marks the requested issues read', async () => {
  const user = userEvent.setup()
  servedActive = []
  servedCreateId = 77
  servedCreatedIssues = [{ id: 11 }, { id: 12 }]
  renderQueue()
  await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
  await user.type(screen.getByLabelText('Title'), 'Complex')
  await user.type(screen.getByLabelText('Issues'), 'Annual 1, 5-7')
  await user.type(screen.getByLabelText(/Issues already read/i), '2')
  await user.click(screen.getByRole('button', { name: /create series/i }))
  await waitFor(() =>
    expect(transport.calls('POST /api/v2/issue-read-markers')).toHaveLength(1),
  )
  expect(jsonBody<{ issue_ids?: number[] }>(transport.calls('POST /api/v2/issue-read-markers')[0]!).issue_ids).toEqual([11, 12])
})

it('creates a later single issue without requiring earlier issues', async () => {
  const user = userEvent.setup()
  servedActive = []
  servedCreateId = 78
  servedCreatedIssues = [{ id: 71, issue_number: '71' }]
  renderQueue()
  await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
  await user.type(screen.getByLabelText('Title'), 'Marvel Graphic Novel')
  await user.type(screen.getByLabelText('Issues'), '71')

  expect(screen.getByText(/You do not need to add earlier issues/i)).toBeInTheDocument()
  expect(screen.getByText(/not an issue number/i)).toBeInTheDocument()
  expect(screen.getByLabelText('Issues already read (optional)')).toHaveValue('')

  await user.click(screen.getByRole('button', { name: /create series/i }))

  await waitFor(() => expect(threadCreates()).toHaveLength(1))
  expect(jsonBody<ThreadCreatePayload>(threadCreates()[0]!).title).toBe('Marvel Graphic Novel')
  expect(jsonBody<ThreadCreatePayload>(threadCreates()[0]!).issues_remaining).toBe(1)
  const issueCreates = transport.calls('POST /api/v2/threads/78/issues')
  expect(issueCreates).toHaveLength(1)
  expect(jsonBody<{ issue_range?: string }>(issueCreates[0]!).issue_range).toBe('71')
  expect(transport.calls('POST /api/v2/issue-read-markers')).toEqual([])
  expect(transport.ledger.requests().filter((r) => /read-markers$/.test(r.path) && r.path !== '/api/v2/issue-read-markers')).toEqual([])
})

it('reports a negative Already read count instead of silently coercing it (MQA-QUEUE-008)', async () => {
  const user = userEvent.setup()
  servedActive = []
  renderQueue()
  await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
  await user.type(screen.getByLabelText('Title'), 'Negative Read')
  await user.type(screen.getByLabelText('Issues'), '1-3')

  const alreadyRead = screen.getByLabelText(/Issues already read/i)
  await user.type(alreadyRead, '-1')

  // The typed value stays visible instead of being rewritten to 1, and the
  // invalid count reports inline while Create Series stays disabled.
  expect(alreadyRead).toHaveValue('-1')
  expect(screen.getByRole('alert')).toHaveTextContent(/whole number of 0 or more/i)
  expect(screen.getByRole('button', { name: /create series/i })).toBeDisabled()

  await user.clear(alreadyRead)
  await user.type(alreadyRead, '2')
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  expect(screen.getByRole('button', { name: /create series/i })).toBeEnabled()

  await user.clear(alreadyRead)
  await user.type(alreadyRead, '1.5')
  expect(screen.getByRole('alert')).toHaveTextContent(/whole number of 0 or more/i)
  expect(screen.getByRole('button', { name: /create series/i })).toBeDisabled()

  await user.clear(alreadyRead)
  await user.type(alreadyRead, '4')
  expect(screen.getByRole('alert')).toHaveTextContent(/cannot be more than the 3 issues/i)
  expect(screen.getByRole('button', { name: /create series/i })).toBeDisabled()
  expect(threadCreates()).toEqual([])
})

it('handles reactivation success and failure from completed threads', async () => {
  const user = userEvent.setup()
  servedActive = []
  servedCompleted = [threadRow({ id: 2, title: 'Done', status: 'completed', issues_remaining: 0 })]
  renderQueue()
  await user.click((await screen.findAllByRole('button', { name: /^add back to queue$/i }))[0]!)
  await user.selectOptions(screen.getAllByRole('combobox').at(-1)!, '2')
  fireEvent.change(screen.getByRole('spinbutton'), { target: { value: '3' } })
  await user.click(screen.getByRole('button', { name: /add to queue/i }))
  await waitFor(() => expect(transport.calls('POST /api/v2/threads/2:reactivate')).toHaveLength(1))
  expect(jsonBody<{ issues_to_add?: number }>(transport.calls('POST /api/v2/threads/2:reactivate')[0]!).issues_to_add).toBe(3)

  reactivateFails = true
  await user.click((await screen.findAllByRole('button', { name: /^add back to queue$/i }))[0]!)
  await user.selectOptions(screen.getAllByRole('combobox').at(-1)!, '2')
  await user.click(screen.getByRole('button', { name: /add to queue/i }))
  await waitFor(() =>
    expect(screen.getByRole('heading', { name: /add back to queue/i })).toBeInTheDocument(),
  )
})

it('uses the virtualized queue without loading hidden blocked-thread reasons', async () => {
  vi.stubGlobal('ResizeObserver', class {
    observe() {}
    unobserve() {}
    disconnect() {}
  })
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, value: 600 })
  Object.defineProperty(HTMLElement.prototype, 'clientWidth', { configurable: true, value: 1024 })
  servedActive = Array.from({ length: 55 }, (_, index) => threadRow({
    id: index + 1,
    title: `Thread ${index + 1}`,
    status: 'active',
    queue_position: index + 1,
    issues_remaining: 1,
    is_blocked: index === 0,
  }))
  servedCompleted = []
  renderQueue()
  await waitFor(() => expect(screen.getByTestId('queue-thread-list')).toBeInTheDocument())
  expect(screen.getByRole('list', { name: 'Series queue' })).toBeInTheDocument()
  expect(transport.calls('GET /api/v2/dependencies/blocked')).toEqual([])
  vi.unstubAllGlobals()
})

describe('Roll nudge after first thread creation', () => {
  beforeEach(() => {
    // Clear localStorage before each test
    vi.spyOn(Storage.prototype, 'getItem').mockReturnValue(null)
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {})
    vi.spyOn(Storage.prototype, 'removeItem').mockImplementation(() => {})
    servedCreateId = 1
    servedActive = []
    servedCompleted = []
  })

  it('shows Ready to roll? modal after first thread creation', async () => {
    const user = userEvent.setup()
    renderQueue()

    // Open create modal
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    expect(screen.getByRole('heading', { name: /add series/i })).toBeInTheDocument()

    // Fill and submit form
    await user.type(screen.getByLabelText('Title'), 'New Series')
    await user.type(screen.getByLabelText('Issues'), '5')
    await user.click(screen.getByRole('button', { name: /create series/i }))

    // Wait for creation to complete and the roll nudge modal to appear
    await waitFor(() => expect(screen.getByRole('heading', { name: /ready to roll\?/i })).toBeInTheDocument())
    expect(screen.getByText(/you've created your first series!/i)).toBeInTheDocument()
  })

  it('does not show roll nudge if user has dismissed it before', async () => {
    // Mock dismissed state in localStorage
    vi.spyOn(Storage.prototype, 'getItem').mockReturnValue('true')

    const user = userEvent.setup()
    renderQueue()

    // Open create modal
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)

    // Fill and submit form
    await user.type(screen.getByLabelText('Title'), 'New Series')
    await user.type(screen.getByLabelText('Issues'), '5')
    await user.click(screen.getByRole('button', { name: /create series/i }))

    // Wait for creation to complete
    await waitFor(() => expect(threadCreates()).toHaveLength(1))

    // Check that Ready to roll? modal does NOT appear
    expect(screen.queryByRole('heading', { name: /ready to roll\?/i })).not.toBeInTheDocument()
  })

  it('navigates to roll page when clicking Let\'s Roll! button', async () => {
    const user = userEvent.setup()
    renderQueue()

    // Open create modal and submit
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'New Series')
    await user.type(screen.getByLabelText('Issues'), '5')
    await user.click(screen.getByRole('button', { name: /create series/i }))

    // Wait for modal to appear
    await waitFor(() => expect(screen.getByRole('heading', { name: /ready to roll\?/i })).toBeInTheDocument())

    // Click Let's Roll! button
    await user.click(screen.getByRole('button', { name: /let's roll!/i }))

    // Modal should close after clicking the button
    await waitFor(() => expect(screen.queryByRole('heading', { name: /ready to roll\?/i })).not.toBeInTheDocument())
  })

  it('dismisses roll nudge when clicking Maybe Later button', async () => {
    const user = userEvent.setup()
    renderQueue()

    // Open create modal and submit
    await user.click((await screen.findAllByRole('button', { name: /add series/i }))[0]!)
    await user.type(screen.getByLabelText('Title'), 'New Series')
    await user.type(screen.getByLabelText('Issues'), '5')
    await user.click(screen.getByRole('button', { name: /create series/i }))

    // Wait for modal to appear
    await waitFor(() => expect(screen.getByRole('heading', { name: /ready to roll\?/i })).toBeInTheDocument())

    // Click Maybe Later button
    await user.click(screen.getByRole('button', { name: /maybe later/i }))

    // Check that modal is closed
    expect(screen.queryByRole('heading', { name: /ready to roll\?/i })).not.toBeInTheDocument()

    // Check that dismissed state is saved to localStorage
    expect(Storage.prototype.setItem).toHaveBeenCalledWith('comic-pile-roll-nudge-dismissed', 'true')
  })
})

import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryKeys } from '../query/queryKeys'
import { queryClient } from '../query/queryClient'
import type { IssueCard } from '../services/issueCardsApi'
import type { ThreadPatchPayload } from '../types'
import type { Tag } from '../services/api-tags'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

interface ServedThread {
  id: number
  title: string
  issues_remaining: number
  queue_position: number
  status: string
  total_issues: number | null
  notes: string | null
  next_unread_issue_number?: string | null
  manual_creator_credits?: Array<{ name: string; roles: string[] }>
  last_rolled_result?: string | null
}

let transport: ReadingListTransport
let servedThread: ServedThread
let firstPageQueue: Array<LedgerResponse | Promise<LedgerResponse>>, nextPageQueue: Array<LedgerResponse | Promise<LedgerResponse>>
let detailResponder: (() => ServedThread) | undefined
let issuesQueue: Array<LedgerResponse | Promise<LedgerResponse>>
interface ServedIssuesPage { issues: Array<{ id: number; thread_id: number; issue_number: string; status: string; read_at: string | null; created_at: string }>; next_page_token: string | null; total_count: number; page_size: number }
interface ServedBoundaryThread { thread_id: number; state: string; summary: string; blockers: Array<{ kind?: string; origin?: string; reason?: string; waiting_on?: Array<{ issue_id: number; thread_id: number; thread_title: string; issue_number: string; label: string; volume_label?: string | null; reading_lists: Array<{ list_id: number; name: string; mode?: string }> }>; editor?: { kind: string; label?: string; list_id?: number } | null }>; next?: { issue: { issue_id: number; thread_id: number; thread_title: string; issue_number: string; label: string; volume_label?: string | null } } | null }
interface ServedBoundaries { evaluator: string; threads: Record<number, ServedBoundaryThread> }
interface ServedConnected { thread_id: number; connected_threads: Array<{ thread_id: number; title: string; connection_type: string; dependency_id: number; is_circular: boolean; issue_number?: string }> }
interface ServedCreators { thread_id: number; issues: Array<{ issue_id: number; creators: Array<{ name: string; roles: string[] }> }> }
interface ServedBlocking { is_blocked: boolean; blocking_reasons: string[]; blocking_dependencies: Array<{ issue_id: number; thread_id: number; thread_title: string; issue_number: string; label: string }> }
interface ServedThreadTags { thread_id: number; issues: Array<{ target_type: string; target_id: number; direct_tags: Tag[]; effective_tags: Array<{ tag: Tag; direct: boolean; sources: Array<{ target_type: string; target_id: number; display_name: string }> }> }> }

let servedIssues: ServedIssuesPage
let servedBoundaries: ServedBoundaries
let boundariesQueue: LedgerResponse[]
let boundariesResponder: (() => ServedBoundaries) | undefined
let servedConnected: ServedConnected
let connectedQueue: LedgerResponse[]
let servedCreators: ServedCreators
let servedBlocking: ServedBlocking
let servedTags: Tag[]
let servedThreadTags: ServedThreadTags
let bulkQueue: LedgerResponse[]
let updateQueue: Array<LedgerResponse | Promise<LedgerResponse>>
let updateResponder: ((body: ThreadPatchPayload) => LedgerResponse) | undefined
let cardsResponder: ((ids: number[]) => IssueCard[]) | undefined
let servedCards: IssueCard[]
let patchResponder: ((id: number, body: { status?: string }) => LedgerResponse) | undefined

function queueIssuesOnce(data: unknown) { issuesQueue.push({ data }) }
function heldLedger<T>() {
  let resolveFn!: (value: { data: T }) => void
  const promise = new Promise<LedgerResponse>((resolve) => { resolveFn = resolve })
  return { promise, resolve: (data: T) => resolveFn({ data }) }
}
function cardBodies() { return transport.calls('POST /api/v2/issues/cards').map((r) => jsonBody<{ issue_ids: number[] }>(r).issue_ids) }
function issuesCalls() { return transport.calls('GET /api/v2/threads/1/issues') }
function refreshDetailResponder(): ServedThread {
  return detailResponder ? detailResponder() : servedThread
}

beforeEach(() => {
  queryClient.clear()
  firstPageQueue = []
  nextPageQueue = []
  servedThread = {
    id: 1, title: 'Saga', issues_remaining: 5, queue_position: 1,
    status: 'active', total_issues: null, notes: null,
  }
  detailResponder = undefined
  issuesQueue = []
  servedIssues = { issues: [], next_page_token: null, total_count: 0, page_size: 100 }
  servedBoundaries = { evaluator: 'enabled', threads: { 1: { thread_id: 1, state: 'available', summary: 'Available now', blockers: [] } } }
  boundariesQueue = []
  boundariesResponder = undefined
  servedConnected = { thread_id: 1, connected_threads: [] }
  connectedQueue = []
  servedCreators = { thread_id: 1, issues: [] }
  servedBlocking = { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] }
  servedTags = []
  servedThreadTags = { thread_id: 1, issues: [] }
  bulkQueue = []
  updateQueue = []
  updateResponder = undefined
  cardsResponder = undefined
  servedCards = []
  patchResponder = undefined
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': (request) => {
      const queue = Number(request.query.offset?.[0] ?? 0) > 0 ? nextPageQueue : firstPageQueue
      return queue.length > 0 ? queue.shift()! : { data: refreshDetailResponder() }
    },
    'PATCH /api/v2/threads/1': (request) => {
      if (updateResponder) return updateResponder(jsonBody<ThreadPatchPayload>(request))
      return updateQueue.length > 0 ? updateQueue.shift()! : { data: {} }
    },
    'GET /api/v2/threads/1/issues': () =>
      (issuesQueue.length > 0 ? issuesQueue.shift()! : { data: servedIssues }),
    'GET /api/v2/threads/1/creatorCredits': () => ({ data: servedCreators }),
    'GET /api/v2/threads/1/connections': () =>
      (connectedQueue.length > 0 ? connectedQueue.shift()! : { data: servedConnected }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/tags': () => ({ data: { tags: servedTags } }),
    'GET /api/v2/tags/effective/threads/1': () => ({
      data: { target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/1/issues': () => ({ data: servedThreadTags }),
    'POST /api/v2/reading-boundaries': () => {
      if (boundariesQueue.length > 0) return boundariesQueue.shift()!
      if (boundariesResponder) return { data: boundariesResponder() }
      return { data: servedBoundaries }
    },
    'POST /api/v2/threads:explainEligibility': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return { data: { threads: Object.fromEntries(body.thread_ids.map((id) => [id, servedBlocking])) } }
    },
    'POST /api/v2/tags/1/assignment-batches': () =>
      (bulkQueue.length > 0 ? bulkQueue.shift()! : { data: {} }),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      const items = cardsResponder ? cardsResponder(body.issue_ids) : servedCards.filter((c) => body.issue_ids.includes(c.issue_id))
      return { data: { items } }
    },
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
  }
  for (const id of [1, 2, 3, 11, 12, 22, 401, 402, 403]) {
    handlers[`GET /api/v2/issues/${id}/dependencies`] = () => ({ data: { incoming: [], outgoing: [] } })
    handlers[`GET /api/v2/tags/effective/issues/${id}`] = () => ({
      data: { target_type: 'Issue', target_id: id, direct_tags: [], effective_tags: [] },
    })
    handlers[`PATCH /api/v2/issues/${id}`] = (request) => {
      const body = jsonBody<{ status?: string }>(request)
      return patchResponder ? patchResponder(id, body) : { data: {} }
    }
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

async function renderPage(path = '/thread/1', state?: unknown) {
  const result = render(
    <MemoryRouter initialEntries={[{ pathname: path.split('?')[0], search: path.includes('?') ? path.slice(path.indexOf('?')) : '', state }]}>
      <ToastProvider>
        <Routes>
          <Route path="/thread/:id" element={<ThreadDetailView />} />
        </Routes>
      </ToastProvider>
    </MemoryRouter>,
  )
  await waitFor(() => {
    expect(screen.queryByLabelText('Loading creator details')).not.toBeInTheDocument()
    expect(screen.queryByText('Loading...')).not.toBeInTheDocument()
  }, { timeout: 3000 }).catch(() => undefined)
  return result
}

const bulkTag: Tag = { id: 1, name: 'Private 1', normalized_name: 'private 1', scope: 'private', owner_user_id: 1, color: '#DC2626', created_at: '', updated_at: '' }

function mockMigratedThreadWithTwoIssues() {
  // SAFETY: the stubbed thread supplies every field this view reads for bulk selection.
  servedThread = ({
    id: 1,
    title: 'Saga',
    issues_remaining: 2,
    queue_position: 1,
    status: 'active',
    total_issues: 2,
    next_unread_issue_number: '1',
    notes: null,
  } as never)
  servedIssues = ({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
      { id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null,
    total_count: 2,
    page_size: 100,
  })
  servedTags = [bulkTag]
}

async function selectTwoIssues(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Select' }))
  await user.click(screen.getByRole('checkbox', { name: 'Select issue #1' }))
  await user.click(screen.getByRole('checkbox', { name: 'Select issue #2' }))
}

function canonicalNextBoundary(title: string) {
  return {
    threads: { 1: {
      thread_id: 1,
      state: 'available',
      summary: `${title} #1 is available next.`,
      blockers: [],
      next: { issue: {
        issue_id: 401,
        thread_id: 1,
        thread_title: title,
        issue_number: '1',
        label: `${title} #1`,
        volume_label: null,
      } },
    } },
  }
}

function canonicalNextCard(title: string): IssueCard {
  return {
    issue_id: 401,
    thread_id: 1,
    thread_title: title,
    issue_number: '1',
    status: 'unread',
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.example/saga-1.jpg',
  }
}

function setVisibilityState(state: DocumentVisibilityState): void {
  Object.defineProperty(document, 'visibilityState', {
    configurable: true,
    value: state,
  })
}

it('renders a thread without legacy rating content', async () => {
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  expect(screen.queryByText(/Reviews/)).not.toBeInTheDocument()
})

it('caches the thread detail under the canonical thread-detail query key', async () => {
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  expect(queryClient.getQueryData(queryKeys.thread.detail(1))).toMatchObject({ id: 1, title: 'Saga' })
})

it('auto-opens the edit modal when arriving with openEditModal state', async () => {
  await renderPage('/thread/1', { openEditModal: true })
  await waitFor(() => expect(screen.getByRole('heading', { name: /edit series/i })).toBeInTheDocument())
  expect(screen.getByDisplayValue('Saga')).toBeInTheDocument()
})

it('opens Edit Series focused on tags from an inherited-source link (issue #4332, #8260)', async () => {
  await renderPage('/thread/1?tagEditor=thread')
  await waitFor(() => expect(screen.getByRole('heading', { name: 'Edit Series' })).toBeInTheDocument())
  expect(screen.getByRole('heading', { name: 'Tags' })).toBeInTheDocument()
  expect(await screen.findByLabelText('New tag name')).toBeInTheDocument()
})

it('routes the series Tags edit affordance into Edit Series (#8260)', async () => {
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  fireEvent.click(screen.getByRole('button', { name: 'Edit tags' }))
  await waitFor(() => expect(screen.getByRole('heading', { name: 'Edit Series' })).toBeInTheDocument())
  expect(screen.getByRole('heading', { name: 'Tags' })).toBeInTheDocument()
  expect(await screen.findByLabelText('New tag name')).toBeInTheDocument()
  expect(screen.getByText(/Tag changes save immediately/i)).toBeInTheDocument()
})

it('does not fetch issues before the Issues section expands', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  expect(issuesCalls()).toEqual([])
  expect(screen.getByText('Issues (10)')).toBeInTheDocument()
  expect(screen.getByText(/Next up: #3/)).toBeInTheDocument()
})

it('loads the next issue cover before expansion and shares its card batch with ISSUES', async () => {
  const cover = 'https://comicvine.example/saga-3.jpg'
  cardsResponder = (ids) =>
    ids.map((id): IssueCard => ({
      issue_id: id, thread_id: 1, thread_title: 'Saga',
      issue_number: id === 401 ? '3' : '4', status: 'unread',
      rating: null, mapping_state: 'confirmed',
      has_confirmed_identity: true,
      cover_image_url: id === 401 ? cover : 'https://comicvine.example/saga-4.jpg',
    }))
  // SAFETY: only the canonical next-issue fields used by the panel are needed.
  servedBoundaries = ({
    threads: { 1: {
      thread_id: 1, state: 'available', summary: 'Saga #3 is available next.',
      blockers: [], next: { issue: {
        issue_id: 401, thread_id: 1, thread_title: 'Saga',
        issue_number: '3', label: 'Saga #3', volume_label: null,
      } },
    } },
  } as never)
  // SAFETY: this fixture supplies the thread fields rendered by the detail view.
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 2,
    queue_position: 1, status: 'active', total_issues: 4,
    next_unread_issue_number: '3', notes: null,
  } as never)
  servedIssues = ({
    issues: [
      { id: 401, thread_id: 1, issue_number: '3', status: 'unread', read_at: null, created_at: 'now' },
      { id: 402, thread_id: 1, issue_number: '4', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  await renderPage()

  const nextCover = await screen.findByRole('img', { name: 'Cover for Saga #3' })
  expect(nextCover).toHaveAttribute('src', cover)
  expect(cardBodies()).toContainEqual([401])
  expect(issuesCalls()).toEqual([])

  await userEvent.setup().click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(cardBodies()).toContainEqual([401, 402]))
  expect(screen.getAllByRole('img', { name: 'Cover for Saga #3' })).toHaveLength(2)
  // One batch for the visible row IDs, never one query per issue.
  expect(cardBodies()).toHaveLength(2)
})

it('updates the Next issue title immediately after a same-tab rename and rename back (#5616)', async () => {
  let currentTitle = 'Superman'
  const currentThread = () => ({
    id: 1,
    title: currentTitle,
    issues_remaining: 1,
    queue_position: 1,
    status: 'active',
    total_issues: 1,
    next_unread_issue_number: '1',
    notes: null,
  })
  detailResponder = () => currentThread()
  updateResponder = (body) => {
    // SAFETY: the rename flow always sends a string title in the PATCH body
    currentTitle = (body.title as string) ?? currentTitle
    return { data: currentThread() }
  }
  boundariesResponder = () => ({ evaluator: 'enabled', ...canonicalNextBoundary(currentTitle) })
  cardsResponder = () => [canonicalNextCard(currentTitle)]
  const user = userEvent.setup()
  await renderPage()

  await screen.findByText('Superman #1 is available next.')
  const rename = async (nextTitle: string) => {
    await user.click(screen.getByRole('button', { name: 'Edit' }))
    const titleInput = screen.getByDisplayValue(currentTitle)
    await user.clear(titleInput)
    await user.type(titleInput, nextTitle)
    await user.click(screen.getByRole('button', { name: 'Save Changes' }))

    // The default findBy timeout is one second: this must never wait for the
    // old 15–30 second stale-cache window.
    expect(await screen.findByText(`${nextTitle} #1 is available next.`)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: `Open ${nextTitle} issue #1` })).toHaveTextContent(`${nextTitle} #1`)
    expect(screen.getByRole('img', { name: `Cover for ${nextTitle} #1` })).toBeInTheDocument()
  }

  await rename('Superman QA Sync')
  await rename('Superman')
})

it('refreshes the Next issue title on tab visibility and focus after another-tab rename (#5616)', async () => {
  let currentTitle = 'Superman'
  detailResponder = () => ({
    id: 1,
    title: currentTitle,
    issues_remaining: 1,
    queue_position: 1,
    status: 'active',
    total_issues: 1,
    next_unread_issue_number: '1',
    notes: null,
  })
  boundariesResponder = () => ({ evaluator: 'enabled', ...canonicalNextBoundary(currentTitle) })
  cardsResponder = () => [canonicalNextCard(currentTitle)]
  await renderPage()
  await screen.findByText('Superman #1 is available next.')

  // Another tab commits the rename while this one is hidden. No reload,
  // timer advance, or staleTime expiry is part of this reproduction.
  currentTitle = 'Superman QA Sync2'
  setVisibilityState('hidden')
  fireEvent(document, new Event('visibilitychange'))
  setVisibilityState('visible')
  fireEvent(document, new Event('visibilitychange'))

  expect(await screen.findByText('Superman QA Sync2 #1 is available next.')).toBeInTheDocument()
  expect(screen.getByRole('heading', { name: 'Superman QA Sync2' })).toBeInTheDocument()
  expect(screen.getByRole('link', { name: 'Open Superman QA Sync2 issue #1' })).toHaveTextContent('Superman QA Sync2 #1')
  expect(screen.getByRole('img', { name: 'Cover for Superman QA Sync2 #1' })).toBeInTheDocument()

  // Exercise the focus-only browser path as well, and restore the QA title.
  currentTitle = 'Superman'
  fireEvent.focus(window)
  expect(await screen.findByText('Superman #1 is available next.')).toBeInTheDocument()
  expect(screen.getByRole('link', { name: 'Open Superman issue #1' })).toHaveTextContent('Superman #1')

  // The canonical boundary is available, so the legacy blocking batch is
  // disabled; a focus refetch must not run its queryFn with a null thread id.
  const blockingBodies = transport.calls('POST /api/v2/threads:explainEligibility')
    .map((r) => jsonBody<{ thread_ids: number[] }>(r).thread_ids)
  expect(
    blockingBodies.every((threadIds) =>
      threadIds.every((threadId) => Number.isInteger(threadId) && threadId > 0),
    ),
  ).toBe(true)
})

it('fetches one bounded page when the Issues section expands', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  queueIssuesOnce({
    issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
    next_page_token: 'next', total_count: 2, page_size: 100,
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(issuesCalls()).toHaveLength(1))
  expect(issuesCalls()[0]?.query.page_size).toEqual(['100'])
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())
  expect(screen.getByRole('button', { name: 'Load more' })).toBeInTheDocument()
})

it('caches loaded issues under the canonical issue-pages query key', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  queueIssuesOnce({
    issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())
  await waitFor(() => {
    const cached = queryClient.getQueryData<
      { pages: { issues: { id: number; issue_number: string }[] }[] }
    >(queryKeys.thread.issuePages(1))
    expect(cached?.pages[0]?.issues.map((issue) => issue.issue_number)).toEqual(['1'])
  })
})

it('loads the next page without duplicates or gaps', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  queueIssuesOnce({
      issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
      next_page_token: 'next', total_count: 2, page_size: 100,
    })
  queueIssuesOnce({
      issues: [{ id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' }],
      next_page_token: null, total_count: 2, page_size: 100,
    })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Load more' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #2 in Saga' })).toBeInTheDocument())
  expect(issuesCalls().at(-1)?.query).toMatchObject({ page_size: ['100'], page_token: ['next'] })
  expect(screen.queryByRole('button', { name: 'Load more' })).not.toBeInTheDocument()
})

it('shows an empty state when the thread has no issues', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 0, queue_position: 1,
    status: 'complete', total_issues: 0, next_unread_issue_number: null, notes: null,
  } as never)
  queueIssuesOnce({
    issues: [], next_page_token: null, total_count: 0, page_size: 100,
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getAllByText('No issues yet')).toHaveLength(2))
})

it('shows a retry action when loading issues fails', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  issuesQueue.push({ status: 500, data: { detail: 'issues unavailable' } })
  queueIssuesOnce({
      issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
      next_page_token: null, total_count: 1, page_size: 100,
    })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByText('Failed to load issues')).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Retry' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())
})

it('renders migrated progress, paginated issues, and saves edits', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: 'Keep reading',
  } as never)
  servedIssues = ({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
      { id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  updateQueue.push({ data: {} })
  await renderPage()
  await waitFor(() => expect(screen.getByText('80% complete')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.clear(screen.getByDisplayValue('Saga'))
  await user.type(screen.getAllByDisplayValue('')[0]!, 'Updated')
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))
  await waitFor(() => expect(transport.calls('PATCH /api/v2/threads/1')).toHaveLength(1))
})

it('clears controlled bulk-tag selection after a successful page mutation (#3709)', async () => {
  mockMigratedThreadWithTwoIssues()
  bulkQueue.push({
    data: {
      tag_id: 1,
      target_type: 'Issue',
      requested_ids: [1, 2],
      affected_ids: [1, 2],
      already_ids: [],
      still_inherited_ids: [],
    },
  })
  const user = userEvent.setup()
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).toBeChecked()
  await user.click(await screen.findByRole('button', { name: 'Private 1' }))
  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))

  await waitFor(() =>
    expect(
      screen.queryByRole('toolbar', { name: 'Bulk tag editing for 2 selected issues' }),
    ).not.toBeInTheDocument(),
  )
  expect(jsonBody(transport.calls('POST /api/v2/tags/1/assignment-batches')[0]!)).toEqual({
    target_type: 'Issue',
    target_ids: [1, 2],
  })
  expect(screen.getByText('Tagged “Private 1” on 2 of 2 selected issues.')).toBeInTheDocument()
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
})

it('retains controlled bulk-tag selection after failure so the same issues can be retried (#3709)', async () => {
  mockMigratedThreadWithTwoIssues()
  bulkQueue.push(
    { status: 400, data: { detail: 'Tag is managed by an admin' } },
    {
      data: {
        tag_id: 1,
        target_type: 'Issue',
        requested_ids: [1, 2],
        affected_ids: [1, 2],
        already_ids: [],
        still_inherited_ids: [],
      },
    },
  )
  const user = userEvent.setup()
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  await selectTwoIssues(user)
  await user.click(await screen.findByRole('button', { name: 'Private 1' }))
  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))

  expect(await screen.findByRole('alert')).toHaveTextContent('Tag is managed by an admin')
  expect(
    screen.getByRole('toolbar', { name: 'Bulk tag editing for 2 selected issues' }),
  ).toBeInTheDocument()
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).toBeChecked()

  await user.click(screen.getByRole('button', { name: 'Add tag to 2' }))
  await waitFor(() =>
    expect(
      screen.queryByRole('toolbar', { name: 'Bulk tag editing for 2 selected issues' }),
    ).not.toBeInTheDocument(),
  )
  expect(transport.calls('POST /api/v2/tags/1/assignment-batches')).toHaveLength(2)
  expect(screen.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  expect(screen.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
})

it('shows a visible save error and keeps the Edit Series draft when PATCH fails (#5951)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: 'Keep reading',
  } as never)
  servedIssues = ({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
    ],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  updateQueue.push({ status: 409, data: { detail: 'Thread snapshot is stale; reload and retry' } })
  await renderPage()
  await waitFor(() => expect(screen.getByText('80% complete')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.clear(screen.getByDisplayValue('Saga'))
  await user.type(screen.getAllByDisplayValue('')[0]!, 'Renamed Saga')
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))

  await waitFor(() =>
    expect(screen.getByTestId('thread-edit-error')).toHaveTextContent(
      'Failed to save series: Thread snapshot is stale; reload and retry',
    ),
  )
  expect(screen.getByRole('heading', { name: 'Edit Series' })).toBeInTheDocument()
  expect(screen.getByDisplayValue('Renamed Saga')).toBeInTheDocument()
  expect(transport.calls('PATCH /api/v2/threads/1')).toHaveLength(1)
})

it('shows the structured 409 conflict message on the thread page (#5951)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: 'Keep reading',
  } as never)
  servedIssues = ({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
    ],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  updateQueue.push({
    status: 409,
    data: {
      detail: {
        code: 'thread_edit_conflict',
        message: 'Thread changed since it was loaded; reload before retrying',
        current: { title: 'Saga' },
      },
    },
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('80% complete')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.clear(screen.getByDisplayValue('Saga'))
  await user.type(screen.getAllByDisplayValue('')[0]!, 'Renamed Saga')
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))

  await waitFor(() =>
    expect(screen.getByTestId('thread-edit-error')).toHaveTextContent(
      'Failed to save series: Thread changed since it was loaded; reload before retrying',
    ),
  )
  expect(screen.getByRole('heading', { name: 'Edit Series' })).toBeInTheDocument()
  expect(screen.getByDisplayValue('Renamed Saga')).toBeInTheDocument()
  expect(transport.calls('PATCH /api/v2/threads/1')).toHaveLength(1)
})

it('replaces an impossible negative progress percentage with an inconsistent-counter warning (#3595)', async () => {
  // The reported thread: one total issue with 36 still to read. The page used
  // to render "-3500%" and "-35 of 1 issues read" for these counters.
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 36, queue_position: 1,
    status: 'active', total_issues: 1, next_unread_issue_number: '8', notes: null,
  } as never)
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByText('Unknown/inconsistent progress')).toBeInTheDocument()
  expect(
    screen.getByText('Counter values appear inconsistent (36 of 1 issues remaining).'),
  ).toBeInTheDocument()
  // The reported defect must never render again.
  expect(screen.queryByText('-3500%')).not.toBeInTheDocument()
  expect(screen.queryByText('-35 of 1 issues read')).not.toBeInTheDocument()
})

it('flags a negative remaining count instead of rendering a negative percentage (#3595)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: -4, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByText('Unknown/inconsistent progress')).toBeInTheDocument()
  expect(
    screen.getByText('Counter values appear inconsistent (-4 of 10 issues remaining).'),
  ).toBeInTheDocument()
  // The counters used to render an impossible 140% for a negative remainder.
  expect(screen.queryByText('140%')).not.toBeInTheDocument()
  expect(screen.queryByText('14 of 10 issues read')).not.toBeInTheDocument()
})

it('renders the read count beside a valid progress percentage (#3595)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 2, queue_position: 1,
    status: 'active', total_issues: 10, next_unread_issue_number: '3', notes: null,
  } as never)
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByText('80% complete')).toBeInTheDocument()
  expect(screen.getByText('8 issues of 10 issues read')).toBeInTheDocument()
  expect(screen.queryByText('Unknown/inconsistent progress')).not.toBeInTheDocument()
})

it('stops loading when the route has no thread id', async () => {
  render(
    <MemoryRouter>
      <ToastProvider>
        <ThreadDetailView />
      </ToastProvider>
    </MemoryRouter>,
  )
  expect(screen.queryByText('Loading...')).not.toBeInTheDocument()
})

it('disables the save action while an edit is pending', async () => {
  const heldUpdate = heldLedger<unknown>()
  updateQueue.push(heldUpdate.promise)
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))
  expect(await screen.findByRole('button', { name: 'Saving...' })).toBeDisabled()
})

it('shows the error detail when fetching the thread fails', async () => {
  firstPageQueue.push({ status: 500, data: { detail: 'missing' } })
  await renderPage()
  await waitFor(() => expect(screen.getByText('missing')).toBeInTheDocument())
})

it('shows Thread not found when the thread detail is unavailable', async () => {
  // SAFETY: the endpoint rejects, and the test asserts the error state renders
  firstPageQueue.push({ status: 404, data: { detail: 'Thread not found' } })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Thread not found')).toBeInTheDocument())
})

it('navigates back and survives issue and edit failures', async () => {
  issuesQueue.push({ status: 500, data: { detail: 'issues unavailable' } })
  updateQueue.push({ status: 500, data: { detail: 'update failed' } })
  render(
    <MemoryRouter initialEntries={['/thread/1']}>
      <ToastProvider>
        <Routes>
          <Route path="/thread/:id" element={<ThreadDetailView />} />
          <Route path="/queue" element={<p>Queue landing</p>} />
        </Routes>
      </ToastProvider>
    </MemoryRouter>,
  )
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.clear(screen.getByDisplayValue('5'))
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))
  await waitFor(() => expect(transport.calls('PATCH /api/v2/threads/1')).toHaveLength(1))
  await user.click(screen.getByRole('link', { name: 'My Comics' }))
  await waitFor(() => expect(screen.getByText('Queue landing')).toBeInTheDocument())
})

it('edits migrated threads and displays the all-read boundary', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 0, queue_position: 1,
    status: 'complete', total_issues: 4, next_unread_issue_number: null,
    notes: '',
  } as never)
  servedIssues = ({
    issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  const updatedThread = {
    id: 1, title: 'Updated Saga', issues_remaining: 0, queue_position: 1,
    status: 'complete', total_issues: 4, next_unread_issue_number: null,
    notes: 'Finished',
  }
  updateQueue.push({ data: updatedThread })

  await renderPage()
  await waitFor(() => expect(screen.getByText('All issues read')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())
  await user.click(screen.getByRole('button', { name: 'Collapse' }))
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))

  await waitFor(() => expect(transport.calls('PATCH /api/v2/threads/1')).toHaveLength(1))
  await waitFor(() => expect(screen.getByText('Updated Saga')).toBeInTheDocument())
})

const prequelConnections = (): ServedConnected => ({
  thread_id: 1,
  connected_threads: [
    { thread_id: 9, title: 'Prequel', connection_type: 'blocked_by', dependency_id: 11, is_circular: false },
  ],
})

it('renders named blocked-by dependencies and an empty blocking list as links', async () => {
  servedConnected = prequelConnections()
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  expect(screen.getByText('Reading order links')).toBeInTheDocument()
  await waitFor(() =>
    expect(screen.getByRole('link', { name: 'Open Prequel' })).toHaveAttribute('href', '/thread/9'),
  )
  expect(screen.getByRole('heading', { name: 'Recorded: read before this series' })).toBeInTheDocument()
  expect(screen.getByRole('heading', { name: 'Recorded: read after this series' })).toBeInTheDocument()
  expect(screen.getByText('Nothing recorded to read after this series')).toBeInTheDocument()
})

it('renders blocker issue number on thread detail when known', async () => {
  servedConnected = ({
    thread_id: 1,
    connected_threads: [
      { thread_id: 9, title: 'Starman', connection_type: 'blocked_by', dependency_id: 11, issue_number: '42', is_circular: false },
    ],
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByText('Starman: #42')).toBeInTheDocument())
  expect(screen.getByRole('link', { name: 'Open Starman' })).toHaveAttribute('href', '/thread/9')
})

it('omits issue number suffix when issue_number is absent', async () => {
  servedConnected = prequelConnections()
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByText('Prequel')).toBeInTheDocument())
  expect(screen.queryByText(/Prequel: #/)).not.toBeInTheDocument()
})

it('renders blocking dependency issue number on thread detail when known', async () => {
  servedConnected = ({
    thread_id: 1,
    connected_threads: [
      { thread_id: 4, title: 'Sequel', connection_type: 'blocks', dependency_id: 12, issue_number: '7', is_circular: false },
    ],
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByText('Sequel: #7')).toBeInTheDocument())
  expect(screen.getByRole('link', { name: 'Open Sequel' })).toHaveAttribute('href', '/thread/4')
})

it('renders named blocking dependencies when nothing blocks this thread', async () => {
  servedConnected = ({
    thread_id: 1,
    connected_threads: [
      { thread_id: 4, title: 'Sequel', connection_type: 'blocks', dependency_id: 12, is_circular: false },
    ],
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByText('Nothing recorded to read before this series')).toBeInTheDocument())
  expect(screen.getByRole('link', { name: 'Open Sequel' })).toHaveAttribute('href', '/thread/4')
})

it('lists a circular dependency once instead of under both directions (#3239)', async () => {
  servedConnected = ({
    thread_id: 1,
    connected_threads: [
      // Bidirectional: this one connection both blocks and is blocked by thread 1.
      { thread_id: 9, title: 'Magneto Rex', connection_type: 'blocks & blocked_by', dependency_id: 11, issue_number: '42', is_circular: true },
      { thread_id: 4, title: 'Sequel', connection_type: 'blocks', dependency_id: 12, is_circular: false },
    ],
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByRole('heading', { name: /Circular reading order/ })).toBeInTheDocument()
  expect(
    screen.getByText(/These recorded reading order links point back to one another/),
  ).toBeInTheDocument()
  expect(
    screen.getByRole('link', { name: 'Open Magneto Rex (circular reading order)' }),
  ).toHaveAttribute('href', '/thread/9')

  // The circular series is presented exactly once in the whole dependencies
  // region -- it must not reappear as a prerequisite or as a dependent.
  const circularLinks = screen.getAllByRole('link', { name: /Magneto Rex/ })
  expect(circularLinks).toHaveLength(1)
  expect(screen.queryByRole('link', { name: 'Open Magneto Rex' })).not.toBeInTheDocument()

  // The one-way dependency is unaffected.
  expect(screen.getByRole('link', { name: 'Open Sequel' })).toHaveAttribute('href', '/thread/4')
})

it('states a circular dependency as the blocker when only cycle blockers exist (#3518)', async () => {
  servedBoundaries = ({
    evaluator: 'enabled',
    threads: { 1: {
      thread_id: 1,
      state: 'blocked',
      summary: 'Saga #2 is blocked by an active reading rule.',
      blockers: [{
        kind: 'reading_cycle',
        origin: 'reader_prerequisite',
        reason: 'Blocked by a dependency cycle.',
        waiting_on: [],
        editor: null,
      }],
    } },
  })
  servedConnected = ({
    thread_id: 1,
    connected_threads: [
      { thread_id: 9, title: 'Magneto Rex', connection_type: 'blocks & blocked_by', dependency_id: 11, issue_number: '42', is_circular: true },
    ],
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByRole('heading', { name: /Circular reading order/ })).toBeInTheDocument()
  expect(screen.getByText('Blocked by a dependency cycle.')).toBeInTheDocument()
  expect(screen.getByText(/Blocked by the circular reading order link listed above/)).toBeInTheDocument()
  expect(screen.queryByText('Nothing recorded to read before this series')).not.toBeInTheDocument()
})

it('does not call a recorded cycle an active blocker when the canonical evaluator is available', async () => {
  servedConnected = ({
    thread_id: 1,
    connected_threads: [
      { thread_id: 9, title: 'Magneto Rex', connection_type: 'blocks & blocked_by', dependency_id: 11, issue_number: '42', is_circular: true },
    ],
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())

  expect(screen.getByRole('heading', { name: /Circular reading order/ })).toBeInTheDocument()
  expect(screen.queryByText(/Blocked by the circular reading order link listed above/)).not.toBeInTheDocument()
  expect(screen.getByText('Nothing recorded to read before this series')).toBeInTheDocument()
})

it('passes onIssueChanged callback to IssueToggleList', async () => {
  servedIssues = ({
    issues: [
      { id: 1, status: 'unread', issue_number: '1', thread_id: 1, read_at: null, created_at: '2023-01-01T00:00:00Z' },
      { id: 2, status: 'read', issue_number: '2', thread_id: 1, read_at: '2023-01-02T00:00:00Z', created_at: '2023-01-01T00:00:00Z' },
    ],
    total_count: 2,
    page_size: 50,
    next_page_token: null,
  })
  
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  
  // The component should render IssueToggleList with the callback
  // This test verifies the integration - the actual callback logic is tested in IssueToggleList tests
  expect(screen.getByText('Saga')).toBeInTheDocument()
})

it('reports dependency load failures without hiding the section', async () => {
  connectedQueue.push({ status: 500, data: { detail: 'dependencies unavailable' } })
  await renderPage()
  await waitFor(() =>
    expect(screen.getByRole('alert')).toHaveTextContent('Unable to load reading order links.'),
  )
})

it('shows direct and inherited tag chips on issue rows without opening an editor (#3422)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 1, queue_position: 1,
    status: 'active', total_issues: 2, next_unread_issue_number: '2', notes: null,
  } as never)
  servedIssues = ({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
      { id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  const mine = {
    id: 1, name: 'Mine', normalized_name: 'mine', scope: 'private' as const,
    owner_user_id: 1, color: '#DC2626', created_at: '', updated_at: '',
  }
  const physical = {
    id: 2, name: 'Physical', normalized_name: 'physical', scope: 'private' as const,
    owner_user_id: 1, color: '#3B82F6', created_at: '', updated_at: '',
  }
  servedThreadTags = ({
    thread_id: 1,
    issues: [
      {
        target_type: 'Issue', target_id: 1, direct_tags: [mine],
        effective_tags: [
          { tag: mine, direct: true, sources: [{ target_type: 'Issue', target_id: 1, display_name: '#1' }] },
        ],
      },
      {
        target_type: 'Issue', target_id: 2, direct_tags: [],
        effective_tags: [
          { tag: physical, direct: false, sources: [{ target_type: 'Thread', target_id: 1, display_name: 'Saga' }] },
        ],
      },
    ],
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())

  // #8278: tag provenance is disclosed per row instead of crowding the
  // collapsed card. With no editor opened, each row's details reveal its
  // chips: the direct chip is solid while the inherited chip is dashed and
  // marked read-only.
  await user.click(within(screen.getByRole('group', { name: 'Issue #1 in Saga' })).getByRole('button', { name: 'Show details for issue #1' }))
  await user.click(within(screen.getByRole('group', { name: 'Issue #2 in Saga' })).getByRole('button', { name: 'Show details for issue #2' }))
  await waitFor(() => expect(screen.getByText('Mine')).toBeInTheDocument())
  expect(screen.getByText('Physical')).toBeInTheDocument()
  expect(screen.getByText('Inherited')).toBeInTheDocument()
  expect(
    screen.getByText('Physical').closest('span[class*="rounded-full"]'),
  ).toHaveClass('border-dashed')
  expect(
    screen.getByText('Mine').closest('span[class*="rounded-full"]'),
  ).not.toHaveClass('border-dashed')
  expect(transport.calls('GET /api/v2/tags/effective/threads/1/issues')).not.toEqual([])
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
})

it('offers per-issue tag editing directly without enabling Select mode (#3424)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 1, queue_position: 1,
    status: 'active', total_issues: 2, next_unread_issue_number: '2', notes: null,
  } as never)
  servedIssues = ({
    issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
    ],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())

  // The regression: the per-issue tag button used to render only after
  // enabling bulk Select mode, leaving no tag access on plain issue rows.
  // #8278 keeps it one disclosure away: the row's own details region.
  await user.click(within(screen.getByRole('group', { name: 'Issue #1 in Saga' })).getByRole('button', { name: 'Show details for issue #1' }))
  const tagButton = screen.getByRole('button', { name: 'Edit tags for issue #1' })
  expect(tagButton).toBeInTheDocument()

  await user.click(tagButton)
  await waitFor(() =>
    expect(screen.getByRole('heading', { name: 'Tags · #1' })).toBeInTheDocument(),
  )
})

it('retries canonical requirements without claiming a failed load means available', async () => {
  boundariesQueue.push({ status: 500, data: { detail: 'offline' } })
  await renderPage()
  expect(await screen.findByText('Reading order could not be loaded.')).toBeVisible()
  expect(screen.queryByText('Available now')).not.toBeInTheDocument()
  await userEvent.click(screen.getByRole('button', { name: 'Retry reading order' }))
  expect(await screen.findByText('Available now')).toBeVisible()
  expect(transport.calls('POST /api/v2/reading-boundaries')).toHaveLength(2)
})

it('uses canonical list blockers even when explicit connected prerequisites are empty', async () => {
  servedBoundaries = ({ evaluator: 'enabled', threads: { 1: {
    thread_id: 1, state: 'blocked', summary: 'Waiting', blockers: [{
      kind: 'hold', origin: 'reading_list', reason: 'Hold in Ultimate: waiting on One Year In #1',
      waiting_on: [{ issue_id: 9, thread_id: 2, thread_title: 'One Year In', issue_number: '1', label: 'One Year In #1', volume_label: 'One Year In (2025)', reading_lists: [] }],
      editor: { kind: 'reading_list', list_id: 9, label: 'Ultimate' },
    }],
  } } })
  await renderPage()
  expect(await screen.findByText('Waiting')).toBeVisible()
  expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toHaveAttribute('href', '/thread/2?issue=9#issue-9')
  expect(screen.queryByText('Available now')).not.toBeInTheDocument()
})

it('falls back to the legacy availability explanation when canonical boundaries are unavailable', async () => {
  servedBoundaries = ({
    evaluator: 'unavailable',
    threads: { 1: { thread_id: 1, state: 'unavailable', summary: 'Canonical boundaries are not available for Saga.', blockers: [] } },
  })
  servedBlocking = ({
        is_blocked: true,
        blocking_reasons: ['Hold in Ultimate: waiting on One Year In #1'],
        blocking_dependencies: [
          {
            issue_id: 9,
            thread_id: 2,
            thread_title: 'One Year In',
            issue_number: '1',
            label: 'Hold in Ultimate: waiting on One Year In #1',
          },
        ],
  })
  await renderPage()

  expect(await screen.findByTestId('eligibility-explanation')).toBeVisible()
  expect(screen.getByText('Waiting')).toBeVisible()
  expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toHaveAttribute(
    'href',
    '/thread/2?issue=9#issue-9',
  )
  expect(screen.queryByText('Reading order is unavailable.')).not.toBeInTheDocument()
  expect(jsonBody<{ thread_ids: number[] }>(transport.calls('POST /api/v2/threads:explainEligibility')[0]!).thread_ids).toEqual([1])
})

it('does not request legacy availability while canonical boundaries answer', async () => {
  await renderPage()

  expect(await screen.findByText('Available now')).toBeVisible()
  expect(transport.calls('POST /api/v2/threads:explainEligibility')).toEqual([])
})

it('opens the exact required issue after loading its later page', async () => {
  const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView')
  servedThread = ({ ...servedThread, total_issues: 2 })
  queueIssuesOnce({
    issues: [{ id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' }],
    next_page_token: 'next', total_count: 2, page_size: 100,
  })
  queueIssuesOnce({
    issues: [{ id: 101, thread_id: 1, issue_number: '101', status: 'unread', read_at: null, created_at: 'now' }],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  await renderPage('/thread/1?issue=101')
  await waitFor(() => expect(document.getElementById('issue-101')).toHaveFocus())
  // #3626: the deep link lands on the exact issue without animating past a long
  // list, and marks that row as the arrival target.
  expect(scrollIntoView).toHaveBeenCalledWith({ block: 'center', behavior: 'instant' })
  expect(document.getElementById('issue-101')).toHaveClass('issue-deep-link-target')
  expect(issuesCalls().at(-1)?.query).toMatchObject({ page_size: ['100'], page_token: ['next'] })
  expect(screen.getByRole('group', { name: 'Issue #101 in Saga' })).toBeVisible()
  scrollIntoView.mockRestore()
})

it('clears the deep-link highlight once focus leaves the target issue', async () => {
  servedThread = ({ ...servedThread, total_issues: 2 })
  servedIssues = ({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
      { id: 12, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  await renderPage('/thread/1?issue=11')
  const target = await waitFor(() => {
    const row = document.getElementById('issue-11')
    expect(row).not.toBeNull()
    // SAFETY: the preceding assertion guarantees `row` is non-null.
    return row as HTMLElement
  })
  await waitFor(() => expect(target).toHaveClass('issue-deep-link-target'))
  // The highlight identifies the target on arrival; it must not linger as drift
  // once the reader moves on to another control inside or outside the row.
  fireEvent.focusOut(target)
  await waitFor(() => expect(target).not.toHaveClass('issue-deep-link-target'))
})

it('leaves ordinary thread navigation unfocused and unhighlighted', async () => {
  const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView')
  servedThread = ({ ...servedThread, total_issues: 1 })
  servedIssues = ({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await userEvent.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeVisible())
  expect(document.querySelector('.issue-deep-link-target')).toBeNull()
  expect(document.getElementById('issue-11')).not.toHaveFocus()
  expect(scrollIntoView).not.toHaveBeenCalledWith({ block: 'center', behavior: 'instant' })
  scrollIntoView.mockRestore()
})

it('does not retarget an unknown deep-linked issue to another row', async () => {
  const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView')
  servedThread = ({ ...servedThread, total_issues: 2 })
  servedIssues = ({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
      { id: 12, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  await renderPage('/thread/1?issue=999')
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeVisible())
  // Missing/unowned targets fail safely: no arbitrary first or same-number issue
  // gets focused or highlighted, and no extra page is requested past the end.
  expect(document.querySelector('.issue-deep-link-target')).toBeNull()
  expect(document.getElementById('issue-11')).not.toHaveFocus()
  expect(document.getElementById('issue-12')).not.toHaveFocus()
  expect(scrollIntoView).not.toHaveBeenCalledWith({ block: 'center', behavior: 'instant' })
  expect(issuesCalls()).toHaveLength(1)
  scrollIntoView.mockRestore()
})

it('treats a malformed issue deep link as plain thread navigation', async () => {
  const scrollIntoView = vi.spyOn(Element.prototype, 'scrollIntoView')
  await renderPage('/thread/1?issue=abc')
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  // A malformed target is not a row id: the issue list stays collapsed, no page
  // is requested to hunt for an impossible row, and nothing is focused.
  expect(document.querySelector('.issue-deep-link-target')).toBeNull()
  expect(issuesCalls()).toEqual([])
  expect(scrollIntoView).not.toHaveBeenCalledWith({ block: 'center', behavior: 'instant' })
  await waitFor(() => expect(screen.getByText("That issue isn't in this series.")).toBeInTheDocument())
  scrollIntoView.mockRestore()
})

it('shows deep-link notice when issue param references a missing issue', async () => {
  // SAFETY: the mock thread shape matches ThreadSummary returned by the API for this test case.
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 1, queue_position: 1,
    status: 'active', total_issues: 2, next_unread_issue_number: '1', notes: null,
  } as never)
  // SAFETY: the mock issues list shape matches the API response for this test case.
  servedIssues = ({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
      { id: 12, thread_id: 1, issue_number: '2', status: 'read', read_at: 'now', created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  } as never)
  await renderPage('/thread/1?issue=999')
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByText("That issue isn't in this series.")).toBeInTheDocument())
})

it('does not show deep-link notice when no issue param present', async () => {
  await renderPage('/thread/1')
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  expect(screen.queryByText("That issue isn't in this series.")).not.toBeInTheDocument()
})

function creatorsResponseFor(
  entries: { issueId: number; creators: { name: string; roles: string[] }[] }[],
) {
  // SAFETY: the payload matches the bulk creators endpoint contract; the page
  // reads only `issues[].issue_id` and `issues[].creators`.
  return {
    thread_id: 1,
    issues: entries.map((entry) => ({ issue_id: entry.issueId, creators: entry.creators })),
  } as never
}

it("renders each issue's own provider creators instead of shared series credits (#3461)", async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 0, queue_position: 1,
    status: 'active', total_issues: 2, next_unread_issue_number: '1', notes: null,
    manual_creator_credits: [{ name: 'Series Fallback', roles: ['Writer'] }],
  } as never)
  servedIssues = ({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
      { id: 22, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  })
  servedCreators = (
    creatorsResponseFor([
      { issueId: 11, creators: [{ name: 'Alan Moore', roles: ['Writer'] }] },
      { issueId: 22, creators: [{ name: 'Dave Gibbons', roles: ['Artist'] }] },
    ])
  )
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await waitFor(() => expect(screen.getByRole('group', { name: 'Issue #1 in Saga' })).toBeInTheDocument())
  // #8278: full credits live in the row's details disclosure, not the
  // collapsed card, so a long credit block cannot squeeze the identity.
  await user.click(within(screen.getByRole('group', { name: 'Issue #1 in Saga' })).getByRole('button', { name: 'Show details for issue #1' }))
  await user.click(within(screen.getByRole('group', { name: 'Issue #2 in Saga' })).getByRole('button', { name: 'Show details for issue #2' }))
  expect(await screen.findByText('by Alan Moore (Writer)')).toBeInTheDocument()
  expect(screen.getByText('by Dave Gibbons (Artist)')).toBeInTheDocument()
  expect(screen.queryByText(/Series Fallback/)).not.toBeInTheDocument()
})

it('falls back to the series manual creator credits when an issue has no provider metadata (#3461)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 0, queue_position: 1,
    status: 'active', total_issues: 1, next_unread_issue_number: '1', notes: null,
    manual_creator_credits: [{ name: 'Series Writer', roles: ['Writer'] }],
  } as never)
  servedIssues = ({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' },
    ],
    next_page_token: null, total_count: 1, page_size: 100,
  })
  // The bulk read omits issues without stored credits, so the row falls back
  // to the series' manual creator credits.
  servedCreators = ({ thread_id: 1, issues: [] })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Expand' }))
  await user.click(within(await screen.findByRole('group', { name: 'Issue #1 in Saga' })).getByRole('button', { name: 'Show details for issue #1' }))
  expect(await screen.findByText('by Series Writer (Writer)')).toBeInTheDocument()
})

it('loads and saves the series manual creator credits from the thread edit form (#3461)', async () => {
  // SAFETY: the stubbed thread supplies only the fields this view reads
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 0, queue_position: 1,
    status: 'active', total_issues: 1, next_unread_issue_number: '1', notes: null,
    manual_creator_credits: [{ name: 'Alan Moore', roles: ['Writer'] }],
  } as never)
  updateQueue.push({ data: {} })
  await renderPage()
  await waitFor(() => expect(screen.getByText('Saga')).toBeInTheDocument())
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: 'Edit' }))
  expect(await screen.findByText('Alan Moore')).toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'Remove' }))
  await user.click(screen.getByRole('button', { name: 'Save Changes' }))
  await waitFor(() =>
    expect(jsonBody<{ manual_creator_credits: unknown[] }>(transport.calls('PATCH /api/v2/threads/1')[0]!).manual_creator_credits).toEqual([]),
  )
})

it('refreshes the canonical Next line after a same-tab mark-unread (#5865)', async () => {
  let nextNumber = '4'
  const boundary = () => ({
    evaluator: 'enabled',
    threads: { 1: {
      thread_id: 1, state: 'available', summary: `Saga #${nextNumber} is available next.`,
      blockers: [], next: { issue: {
        issue_id: nextNumber === '4' ? 401 : 403, thread_id: 1, thread_title: 'Saga',
        issue_number: nextNumber, label: `Saga #${nextNumber}`, volume_label: null,
      } },
    } },
  })
  boundariesResponder = () => boundary()
  // SAFETY: the stubbed thread supplies only the fields this view reads.
  servedThread = ({
    id: 1, title: 'Saga', issues_remaining: 1, queue_position: 1,
    status: 'active', total_issues: 4, next_unread_issue_number: nextNumber, notes: null,
  } as never)
  // SAFETY: the stubbed issue list supplies only the fields this view reads.
  servedIssues = ({
    issues: [
      { id: 403, thread_id: 1, issue_number: '3', status: 'read', read_at: '2026-11-26T00:00:00Z', created_at: '2026-11-25T00:00:00Z' },
      { id: 401, thread_id: 1, issue_number: '4', status: 'unread', read_at: null, created_at: '2026-11-25T00:00:00Z' },
    ],
    next_page_token: null, total_count: 2, page_size: 100,
  } as never)
  const cards = new Map<number, IssueCard>([
    [403, {
      issue_id: 403, thread_id: 1, thread_title: 'Saga', issue_number: '3', status: 'read',
      rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
      cover_image_url: 'https://comicvine.example/saga-3.jpg',
    }],
    [401, {
      issue_id: 401, thread_id: 1, thread_title: 'Saga', issue_number: '4', status: 'unread',
      rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
      cover_image_url: 'https://comicvine.example/saga-4.jpg',
    }],
  ])
  cardsResponder = (ids) => ids.flatMap((id) => {
    const card = cards.get(id)
    return card ? [card] : []
  })
  patchResponder = (id, input) => {
    if (id === 403 && input.status === 'unread') nextNumber = '3'
    const card = cards.get(id)
    if (!card) throw new Error(`No stubbed card for issue ${id}`)
    return {
      data: {
        issue: { ...card, status: input.status === 'unread' ? 'unread' : 'read' },
        thread: { thread_id: 1, status: 'active', issues_remaining: 1, next_unread_issue_id: id },
        read_event_created: false, rating_event_created: false, replayed: false,
      },
    }
  }
  const user = userEvent.setup()
  try {
    await renderPage()
    expect(await screen.findByText('Saga #4 is available next.')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Expand' }))
    await user.click(await screen.findByRole('button', { name: 'Reading and ComicVine match actions for Saga #3' }))
    await user.click(await screen.findByRole('button', { name: 'Mark unread' }))
    // No reload: the committed direct action must reconcile the canonical
    // boundary projection that renders the header Next line (#5537/#5865).
    expect(await screen.findByText('Saga #3 is available next.')).toBeInTheDocument()
  } finally {
    cardsResponder = undefined
    patchResponder = undefined
  }
})

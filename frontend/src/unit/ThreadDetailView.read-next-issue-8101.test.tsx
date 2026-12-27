import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import type { IssueCard } from '../services/issueCardsApi'
import { queryClient } from '../query/queryClient'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport
let read: boolean
let deferredThreadGet: {
  promise: Promise<LedgerResponse>
  started: boolean
  resolve: (response: LedgerResponse) => void
} | null

function holdNextThreadGet() {
  let settle!: (response: LedgerResponse) => void
  const promise = new Promise<LedgerResponse>((resolve) => { settle = resolve })
  deferredThreadGet = {
    promise,
    started: false,
    resolve: (response) => {
      deferredThreadGet = null
      settle(response)
    },
  }
}

interface ServedIssue {
  id: number
  thread_id: number
  issue_number: string
  status: 'read' | 'unread'
  read_at: string | null
  created_at: string
}

function currentThread() {
  return {
    id: 1,
    title: 'Nova',
    issues_remaining: read ? 1 : 2,
    queue_position: 1,
    status: 'active',
    total_issues: 4,
    next_unread_issue_number: read ? '3' : '2',
    next_unread_issue_id: read ? 3 : 2,
    notes: null,
  }
}

function currentIssues(): ServedIssue[] {
  return [
    { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: '2026-12-25T00:00:00Z', created_at: '2026-12-20T00:00:00Z' },
    { id: 2, thread_id: 1, issue_number: '2', status: read ? 'read' : 'unread', read_at: read ? '2026-12-26T00:00:00Z' : null, created_at: '2026-12-20T00:00:00Z' },
    { id: 3, thread_id: 1, issue_number: '3', status: 'unread', read_at: null, created_at: '2026-12-20T00:00:00Z' },
    { id: 4, thread_id: 1, issue_number: '4', status: 'read', read_at: '2026-12-25T00:00:00Z', created_at: '2026-12-20T00:00:00Z' },
  ]
}

function cardsFor(ids: number[]): IssueCard[] {
  return currentIssues()
    .filter((issue) => ids.includes(issue.id))
    .map((issue) => ({
      issue_id: issue.id,
      issue_number: issue.issue_number,
      thread_id: 1,
      thread_title: 'Nova',
      status: issue.status,
      rating: null,
      read_at: issue.read_at,
      mapping_state: 'none',
      has_confirmed_identity: false,
      comicvine_issue_id: null,
      cover_image_url: null,
    }))
}

function boundaries() {
  const issueId = read ? 3 : 2
  const issueNumber = read ? '3' : '2'
  return {
    evaluator: 'enabled',
    threads: {
      1: {
        thread_id: 1,
        state: 'available',
        summary: `Nova #${issueNumber} is available next.`,
        blockers: [],
        next: {
          issue: {
            issue_id: issueId,
            thread_id: 1,
            thread_title: 'Nova',
            issue_number: issueNumber,
            label: `Nova #${issueNumber}`,
            volume_label: null,
          },
        },
      },
    },
  }
}

beforeEach(() => {
  read = false
  deferredThreadGet = null
  queryClient.clear()
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': () => {
      if (deferredThreadGet) {
        deferredThreadGet.started = true
        return deferredThreadGet.promise
      }
      return { data: currentThread() }
    },
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: currentIssues(),
        next_page_token: null,
        total_count: currentIssues().length,
        page_size: 100,
      },
    }),
    'GET /api/v2/threads/1/creatorCredits': () => ({ data: { thread_id: 1, issues: [] } }),
    'GET /api/v2/threads/1/connections': () => ({ data: { thread_id: 1, connected_threads: [] } }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/threads/1': () => ({
      data: { target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/1/issues': () => ({ data: { thread_id: 1, issues: [] } }),
    'POST /api/v2/reading-boundaries': () => ({ data: boundaries() }),
    'POST /api/v2/threads:explainEligibility': () => ({
      data: { threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } },
    }),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return { data: { items: cardsFor(body.issue_ids) } }
    },
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
  }
  for (const id of [1, 2, 3, 4]) {
    handlers[`GET /api/v2/issues/${id}/dependencies`] = () => ({ data: { incoming: [], outgoing: [] } })
    handlers[`GET /api/v2/issues/${id}/comicvine`] = () => ({ data: null })
    handlers[`GET /api/v2/comicvine/issues/${id}/identity`] = () => ({
      data: {
        issue_id: id,
        thread_id: 1,
        thread_title: 'Nova',
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    })
    handlers[`GET /api/v2/tags/effective/issues/${id}`] = () => ({
      data: { target_type: 'Issue', target_id: id, direct_tags: [], effective_tags: [] },
    })
    handlers[`PATCH /api/v2/issues/${id}`] = (request): LedgerResponse => {
      const body = jsonBody<{ status?: 'read' | 'unread'; rating?: number }>(request)
      if (id !== 2 || (body.status !== 'read' && body.status !== 'unread')) {
        throw new Error(`Unexpected PATCH /api/v2/issues/${id}: ${JSON.stringify(body)}`)
      }
      read = body.status === 'read'
      const card = cardsFor([2])[0]!
      return {
        data: {
          issue: {
            ...card,
            status: body.status,
            rating: body.status === 'read' ? body.rating ?? null : null,
            read_at: body.status === 'read' ? '2026-12-26T00:00:00Z' : null,
          },
          thread: {
            thread_id: 1,
            status: 'active',
            issues_remaining: read ? 1 : 2,
            next_unread_issue_id: read ? 3 : 2,
            next_unread_issue_number: read ? '3' : '2',
            reading_progress: read ? '3/4' : '2/4',
            last_rating: body.rating ?? null,
          },
          read_event_created: body.status === 'read',
          rating_event_created: body.rating != null,
          replayed: false,
          final_rating: body.rating ?? null,
        },
      }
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

it('updates the read count and Next issue together after marking an issue read or unread (#8101)', async () => {
  const user = userEvent.setup()
  render(
    <MemoryRouter initialEntries={['/thread/1']}>
      <ToastProvider>
        <Routes>
          <Route path="/thread/:id" element={<ThreadDetailView />} />
        </Routes>
      </ToastProvider>
    </MemoryRouter>,
  )

  expect(await screen.findByText('2 issues of 4 issues read')).toBeInTheDocument()
  expect(screen.getByText('Next issue #2')).toBeInTheDocument()

  await user.click(screen.getByRole('button', { name: 'Expand' }))
  const issueRow = await screen.findByRole('group', { name: 'Issue #2 in Nova' })
  await user.click(within(issueRow).getByRole('button', { name: 'Reading and ComicVine match actions for Nova #2' }))
  await user.click(await within(issueRow).findByRole('button', { name: 'Rate / Mark read' }))
  fireEvent.change(screen.getByRole('slider'), { target: { value: '4' } })

  // Hold the follow-up thread refetch so the test observes the response
  // hydration itself: both header fields must move without waiting for a read.
  holdNextThreadGet()
  await user.click(screen.getByRole('button', { name: 'Mark read & save' }))
  await waitFor(() => expect(deferredThreadGet?.started).toBe(true))
  await waitFor(() => expect(transport.calls('PATCH /api/v2/issues/2')).toHaveLength(1))
  expect(await screen.findByText('3 issues of 4 issues read')).toBeInTheDocument()
  expect(screen.getByText('Next issue #3')).toBeInTheDocument()

  deferredThreadGet?.resolve({ data: currentThread() })
  const markUnread = await within(issueRow).findByRole('button', { name: 'Mark unread' })
  holdNextThreadGet()
  await user.click(markUnread)
  await waitFor(() => expect(deferredThreadGet?.started).toBe(true))
  await waitFor(() => expect(transport.calls('PATCH /api/v2/issues/2')).toHaveLength(2))
  expect(await screen.findByText('2 issues of 4 issues read')).toBeInTheDocument()
  expect(screen.getByText('Next issue #2')).toBeInTheDocument()
  deferredThreadGet?.resolve({ data: currentThread() })
  expect(await within(issueRow).findByRole('button', { name: 'Rate / Mark read' })).toBeInTheDocument()
})

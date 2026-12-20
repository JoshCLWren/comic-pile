import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, expect, it } from 'vitest'

import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import { queryClient } from '../query/queryClient'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

const completedThread = {
  id: 1,
  title: 'Supreme: The New Adventures',
  issues_remaining: 0,
  queue_position: 1,
  status: 'completed',
  total_issues: 6,
  next_unread_issue_number: null,
  notes: null,
  last_rating: null,
}

type ServedThread = Omit<typeof completedThread, 'next_unread_issue_number'> & { next_unread_issue_number: string | null }
let servedThread: ServedThread

interface ServedBoundaryThread {
  thread_id: number
  state: string
  summary: string
  blockers: string[]
  next: { issue: { issue_id: number } } | null
}

interface ServedBoundaries {
  evaluator: string
  threads: Record<number, ServedBoundaryThread>
}

const completedBoundary: ServedBoundaries = {
  evaluator: 'enabled',
  threads: {
    1: {
      thread_id: 1,
      state: 'available',
      summary: 'No unread issues remain.',
      blockers: [],
      next: null,
    },
  },
}

const activeBoundary: ServedBoundaries = {
  evaluator: 'enabled',
  threads: {
    1: {
      thread_id: 1,
      state: 'available',
      summary: 'Next issue #63',
      blockers: [],
      next: { issue: { issue_id: 63 } },
    },
  },
}

let servedBoundaries: ServedBoundaries
let servedIssueIds: number[]
let covers: Record<number, string | null>
let cardStatus: string

function renderPage() {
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
  queryClient.clear()
  servedThread = completedThread
  servedBoundaries = completedBoundary
  servedIssueIds = [43, 48]
  covers = {}
  cardStatus = 'read'
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1': () => ({ data: servedThread }),
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: servedIssueIds.map((id) => ({
          id,
          thread_id: 1,
          issue_number: String(id),
          status: 'read',
          read_at: '2026-01-01T00:00:00Z',
          created_at: 'now',
        })),
        next_page_token: null,
        total_count: servedIssueIds.length,
        page_size: 100,
      },
    }),
    'GET /api/v2/threads/1/creatorCredits': () => ({ data: { issues: [], next_page_token: null } }),
    'GET /api/v2/threads/1/connections': () => ({ data: { connected_threads: [] } }),
    'GET /api/v2/threads/1/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
    'GET /api/v2/threads/1/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/threads': () => ({ data: { threads: [], next_page_token: null } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/threads/1': () => ({
      data: { target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/1/issues': () => ({ data: { thread_id: 1, issues: [] } }),
    'POST /api/v2/reading-boundaries': () => ({ data: servedBoundaries }),
    'POST /api/v2/threads:explainEligibility': () => ({
      data: { threads: { 1: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } },
    }),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return {
        data: {
          items: body.issue_ids.map((id) => ({
            issue_id: id,
            thread_id: 1,
            thread_title: 'Supreme: The New Adventures',
            issue_number: String(id),
            status: cardStatus,
            rating: null,
            mapping_state: 'confirmed',
            has_confirmed_identity: true,
            cover_image_url: id in covers ? covers[id] : `https://cdn.example/${id}.jpg`,
          })),
        },
      }
    },
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
  }
  for (const id of [43, 48, 63]) {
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

function mockCompletedSeriesCoverData(
  options: { issueIds?: number[]; covers?: Record<number, string | null> } = {},
) {
  servedIssueIds = options.issueIds ?? [43, 48]
  covers = options.covers ?? {}
}

it('shows a series cover for a completed thread when no next issue exists (#6209)', async () => {
  mockCompletedSeriesCoverData()
  renderPage()

  await waitFor(() => expect(transport.calls('GET /api/v2/threads/1/issues')).not.toEqual([]))
  await waitFor(() => expect(transport.calls('POST /api/v2/issues/cards')).not.toEqual([]))
  await waitFor(() => expect(screen.queryByTestId('series-detail-hero-cover-placeholder')).not.toBeInTheDocument())
  expect(screen.getByRole('img', { name: 'Supreme: The New Adventures series cover' })).toHaveAttribute(
    'src',
    'https://cdn.example/43.jpg',
  )
})

it('falls back to a later issue cover when the first issue has none (#6209)', async () => {
  mockCompletedSeriesCoverData({ covers: { 43: null } })
  renderPage()

  await waitFor(() => expect(transport.calls('POST /api/v2/issues/cards')).not.toEqual([]))
  await waitFor(() =>
    expect(screen.getByRole('img', { name: 'Supreme: The New Adventures series cover' })).toHaveAttribute(
      'src',
      'https://cdn.example/48.jpg',
    ),
  )
  expect(screen.queryByTestId('series-detail-hero-cover-placeholder')).not.toBeInTheDocument()
})

it('keeps NO COVER only when no issue cover resolves (#6209)', async () => {
  mockCompletedSeriesCoverData({ covers: { 43: null, 48: null } })
  renderPage()

  await waitFor(() => expect(transport.calls('POST /api/v2/issues/cards')).not.toEqual([]))
  await waitFor(() => expect(screen.getByTestId('series-detail-hero-cover-placeholder')).toBeInTheDocument())
  expect(screen.queryByRole('img', { name: 'Supreme: The New Adventures series cover' })).not.toBeInTheDocument()
})

it('keeps the next boundary issue cover for an in-progress series (#6033/#6209)', async () => {
  servedThread = {
    ...completedThread,
    status: 'active',
    issues_remaining: 1,
    next_unread_issue_number: '63',
  }
  servedBoundaries = activeBoundary
  cardStatus = 'unread'
  renderPage()

  await waitFor(() =>
    expect(screen.getByRole('img', { name: 'Supreme: The New Adventures series cover' })).toHaveAttribute(
      'src',
      'https://cdn.example/63.jpg',
    ),
  )
  const cardCalls = transport.calls('POST /api/v2/issues/cards')
  expect(cardCalls.some((request) => JSON.stringify(jsonBody<{ issue_ids: number[] }>(request).issue_ids) === '[63]')).toBe(true)
})

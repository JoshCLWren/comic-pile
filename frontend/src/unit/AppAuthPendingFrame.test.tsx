import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter, useLocation } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import { AuthProvider, AppRoutes } from '../App'
import { clearAccessToken } from '../services/api'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { NavCollapseProvider } from '../contexts/NavCollapseContext'
import { ToastProvider } from '../contexts/ToastProvider'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

const LADDER = [2, 4, 6, 8, 10, 12, 20]
const POOL = [
  { id: 1, title: 'Saga', issueId: 101 },
  { id: 2, title: 'X-Men', issueId: 201 },
]
type AuthMode = 'user' | 'unauthenticated' | 'unavailable' | 'held'
let transport: ReadingListTransport
let authMode: AuthMode
let authDetail: string
let heldAuth: Promise<{ username: string; email: string }> | null
let heldArm: boolean

const LocationProbe = () => {
  const location = useLocation()
  return <div data-testid="location-path">{`${location.pathname}${location.search}`}</div>
}

function facePlan(pool: typeof POOL) {
  const faces: Array<{ number: number; kind: 'comic'; thread_id: number; issue_id: number } | { number: number; kind: 'roll_again' }> =
    pool.map((row, index) => ({ number: index + 1, kind: 'comic' as const, thread_id: row.id, issue_id: row.issueId }))
  for (let number = pool.length + 1; number <= 6; number += 1) faces.push({ number, kind: 'roll_again' as const })
  return { die: 6, comic_count: pool.length, requires_roll: pool.length >= 2, resolving_faces: pool.map((_, i) => i + 1), faces }
}
function poolCard(row: (typeof POOL)[number]) {
  return { issue_id: row.issueId, thread_id: row.id, thread_title: row.title, issue_number: '1', status: 'unread', mapping_state: 'unmapped', has_confirmed_identity: false, cover_image_url: null }
}

beforeEach(() => {
  vi.stubGlobal('IntersectionObserver', class {
    observe(): void { /* no-op */ } unobserve(): void { /* no-op */ } disconnect(): void { /* no-op */ }
    takeRecords(): IntersectionObserverEntry[] { return [] }
  })
  localStorage.clear()
  clearAccessToken()
  delete window.__COMIC_PILE_ACCESS_TOKEN
  authMode = 'unauthenticated'; authDetail = 'unauthenticated'; heldAuth = null; heldArm = false
  const handlers: HandlerMap = {
    'GET /api/v2/auth/me': () => {
      if (authMode === 'held' && heldArm && heldAuth) { heldArm = false; return heldAuth.then((user) => ({ data: user })) }
      if (authMode === 'user') return { data: { username: 'testuser', email: 'test@test.com' } }
      if (authMode === 'unavailable') return { status: 503, data: { detail: 'service unavailable' } }
      return { status: 401, data: { detail: authDetail } }
    },
    'POST /api/v2/auth/refresh': () => ({ status: 401, data: { detail: 'refresh rejected' } }),
    'GET /api/v2/roll/die-state': () => ({ data: { die: 6, ladder: LADDER, default_die: 6, last_roll: null } }),
    'GET /api/v2/roll/eligible-issue-ids': (request) => {
      const snoozed = (request.query.snoozed?.[0] ?? '').split(',').filter(Boolean).map(Number)
      const pool = POOL.filter((row) => !snoozed.includes(row.id))
      return { data: { die: 6, thread_ids: pool.map((r) => r.id), issue_ids: pool.map((r) => r.issueId), pool_reason: 'ready', graph_status: 'ok', face_plan: facePlan(pool) } }
    },
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return { data: { items: POOL.flatMap((row) => (body.issue_ids.includes(row.issueId) ? [poolCard(row)] : [])) } }
    },
    'GET /api/v2/threads': (request) => {
      const collection = request.query.collection?.[0]
      const term = request.query.search?.[0]?.toLowerCase()
      const rows = (collection === 'completed' ? [] : POOL.flatMap((r, i) => (!term || r.title.toLowerCase().includes(term)
        ? [{ id: r.id, title: r.title, status: 'active', queue_position: i + 1, issues_remaining: 5, total_issues: null, is_blocked: false, blocking_reasons: [], created_at: '2024-01-01T00:00:00Z', last_activity_at: null }]
        : [])))
      return { data: { threads: rows, next_page_token: null, total_count: rows.length, active_count: rows.length, filtered_count: rows.length } }
    },
    'POST /api/v2/threads:batchGet': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return { data: { threads: body.thread_ids.flatMap((id) => { const row = POOL.find((r) => r.id === id); return row ? [{ id: row.id, title: row.title, series_cover_image_url: null }] : [] }) } }
    },
    'POST /api/v2/roll/offer': () => ({
      data: {
        thread_id: 2, title: 'X-Men', issues_remaining: 4, queue_position: 2, die_size: 6, result: 2, offset: 0,
        snoozed_count: 0, snoozed_thread_id: null, issue_id: 201, issue_number: '1', next_issue_id: 202, next_issue_number: '2', total_issues: 4, reading_progress: null,
      },
    }),
    'POST /api/v2/roll/unsnooze': (request) => {
      const body = jsonBody<{ thread_id?: number }>(request)
      return { data: { thread_id: body.thread_id ?? 1, restored: false, snoozed_count: 0 } }
    },
    'POST /api/v2/roll/reset': () => ({ data: { die: 6, replayed: false } }),
    'POST /api/v2/queue-orders': () => ({ data: {} }),
    'GET /api/v2/dependencies/blocked': () => ({ data: [] }),
    'POST /api/v2/threads:explainEligibility': () => ({ data: { threads: {} } }),
    'POST /api/v2/reading-boundaries': () => ({ data: { evaluator: 'unavailable', threads: {} } }),
    'GET /api/v2/reading-graph': () => ({
      data: { status: 'ok', cycles: [], cyclic_issue_ids: [], affected_lists: [], affected_threads: [], repairs: [], unresolved_reference_count: 0, frontier_audit: null },
    }),
    'GET /api/v2/roll/tagFilters': () => ({ data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' } }),
    'GET /api/v2/reading-mode': () => ({ data: { bandwidth: null, intent: null, source: null, suggested: false } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'POST /api/v2/threads:checkDuplicates': () => ({ data: { matches: [] } }),
    'GET /api/v2/activity': () => ({ data: { items: [], next_page_token: null } }),
    'GET /api/v2/demo-roll': () => ({
      data: {
        thread_id: 1, title: 'Demo Series', issues_remaining: 4, queue_position: 1, die_size: 20,
        result: 17, offset: 0, snoozed_count: 0, issue_id: 11, issue_number: '1',
        next_issue_id: null, next_issue_number: null, total_issues: 5,
        reading_progress: '1 / 5', explanation: 'Deterministic demo roll.',
      },
    }),
  }
  for (const id of [1, 2, 1000084]) {
    handlers[`GET /api/v2/threads/${id}`] = () => ({
      data: { id, title: id === 1 ? 'Saga' : `Thread ${id}`, status: 'active', queue_position: 1, issues_remaining: 3, total_issues: 10, created_at: '2024-01-01T00:00:00Z', last_activity_at: null },
    })
    handlers[`GET /api/v2/threads/${id}/issues`] = () => ({
      data: { issues: [{ id: 101, thread_id: id, issue_number: '1', status: 'unread', position: 1, created_at: '2026-01-01T00:00:00Z', read_at: null }], total_count: 1, page_size: 100, next_page_token: null },
    })
    handlers[`GET /api/v2/threads/${id}/issueDependencies`] = () => ({ data: { issues: [] } })
    handlers[`GET /api/v2/threads/${id}/dependencies`] = () => ({ data: { blocking: [], blocked_by: [] } })
    handlers[`GET /api/v2/threads/${id}/connections`] = () => ({ data: { connected_threads: [] } })
    handlers[`GET /api/v2/tags/effective/threads/${id}`] = () => ({ data: { target_type: 'thread', target_id: id, direct_tags: [], effective_tags: [] } })
    handlers[`PATCH /api/v2/queue-entries/${id}`] = () => ({ data: {} })
  }
  for (const issueId of [101, 201]) {
    const owner = POOL.find((r) => r.issueId === issueId)!
    handlers[`GET /api/v2/issues/${issueId}`] = () => ({
      data: { id: issueId, thread_id: owner.id, issue_number: '1', status: 'unread', position: 1, created_at: '2026-01-01T00:00:00Z', read_at: null },
    })
    handlers[`GET /api/v2/issues/${issueId}/reader-context`] = () => ({ data: null })
    handlers[`GET /api/v2/issues/${issueId}/comicvine`] = () => ({
      data: {
        comicvine_issue_id: '', comicvine_url: null, series_name: null, series_id: null,
        issue_number: '1', name: null, description: null, image_url: null, cover_date: null, store_date: null,
        creators: [], story_arcs: [], related_characters: [], related_teams: [], related_creators: [],
      },
    })
    handlers[`GET /api/v2/tags/effective/issues/${issueId}`] = () => ({ data: { target_type: 'issue', target_id: issueId, direct_tags: [], effective_tags: [] } })
    handlers[`GET /api/v2/comicvine/issues/${issueId}/identity`] = () => ({
      data: { issue_id: issueId, thread_id: owner.id, thread_title: owner.title, has_confirmed_identity: false, comicvine_issue_id: null, confirmed_mappings: [], candidate_mappings: [], has_unresolved: false },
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

function renderWithAuth(initialEntry = '/') {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[initialEntry]}>
        <AuthProvider>
          <BugReportRestoreProvider>
            <ToastProvider>
              <NavCollapseProvider>
                <LocationProbe />
                <AppRoutes />
              </NavCollapseProvider>
            </ToastProvider>
          </BugReportRestoreProvider>
        </AuthProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('auth-pending frame (issue #7685)', () => {
  function holdAuth(): (user: { username: string; email: string }) => void {
    let resolveAuth!: (value: { username: string; email: string }) => void
    heldAuth = new Promise((resolve) => { resolveAuth = resolve })
    authMode = 'held'; heldArm = true
    window.__COMIC_PILE_ACCESS_TOKEN = 'test-token'
    return (user) => resolveAuth(user)
  }

  const PUBLIC_SHELL_SELECTOR = '[data-public-shell]'

  /** Record inserted DOM text and the public layout mount count in insertion order. */
  function recordInsertions() {
    const texts: string[] = []
    let publicShellMounts = 0
    const observer = new MutationObserver((records) => {
      for (const record of records) {
        for (const node of Array.from(record.addedNodes)) {
          if (node.nodeType === Node.TEXT_NODE) {
            texts.push(node.textContent ?? '')
          } else if (node.nodeType === Node.ELEMENT_NODE) {
            // SAFETY: the nodeType check above guarantees this node is an Element.
            const element = node as Element
            texts.push(element.textContent ?? '')
            if (element.matches(PUBLIC_SHELL_SELECTOR)) publicShellMounts += 1
            publicShellMounts += element.querySelectorAll(PUBLIC_SHELL_SELECTOR).length
          }
        }
      }
    })
    observer.observe(document.body, { subtree: true, childList: true, characterData: true })
    return {
      texts,
      publicShellMounts: () => publicShellMounts,
      stop: () => observer.disconnect(),
    }
  }

  /** Copy only the signed-out surfaces carry; the app frame never does. */
  const SIGNED_OUT_COPY = /Checking authentication|Sign in|Log in/

  test.each([
    ['/', 'root'],
    ['/history', 'private'],
    ['/demo', 'demo'],
  ])('%s (%s route) paints the app frame, not a signed-out screen, while pending', async (path) => {
    const insertions = recordInsertions()
    const resolveAuth = holdAuth()
    renderWithAuth(path)
    await waitFor(() => expect(document.querySelector('[data-authenticated-shell]')).not.toBeNull())
    expect(document.querySelector('[data-app-shell-ready]')).not.toBeNull()
    expect(document.querySelector(PUBLIC_SHELL_SELECTOR)).toBeNull()
    expect(screen.queryByText(/Checking authentication/)).not.toBeInTheDocument()
    expect(screen.queryByText(/Sign in|Log in/)).not.toBeInTheDocument()
    expect(insertions.publicShellMounts()).toBe(0)
    expect(insertions.texts.filter(text => SIGNED_OUT_COPY.test(text))).toEqual([])
    await act(async () => resolveAuth({ username: 'reader', email: 'reader@example.com' }))
    insertions.stop()
    expect(insertions.publicShellMounts()).toBe(0)
  })

  test('a demo route resolving signed-in never mounts the public layout', async () => {
    const insertions = recordInsertions()
    const resolveAuth = holdAuth()
    renderWithAuth('/demo')
    await waitFor(() => expect(document.querySelector('[data-authenticated-shell]')).not.toBeNull())
    // The demo payload arrives while the session probe is still held: if
    // "checking" were treated as signed out, the guest layout and its sign-in
    // CTA would mount in this window.
    await waitFor(() => expect(transport.calls('GET /api/v2/demo-roll').length).toBeGreaterThan(0))
    // The page's own seeding skeleton, not guest content, while pending.
    expect(screen.getByTestId('demo-roll-loading')).toBeInTheDocument()
    await act(async () => resolveAuth({ username: 'reader', email: 'reader@example.com' }))
    expect(await screen.findByRole('heading', { name: 'Try a sample roll' })).toBeInTheDocument()
    insertions.stop()
    // The public layout mount count is zero, and no added subtree ever carried
    // sign-in copy.
    expect(insertions.publicShellMounts()).toBe(0)
    expect(insertions.texts.filter(text => SIGNED_OUT_COPY.test(text))).toEqual([])
    expect(document.querySelectorAll(PUBLIC_SHELL_SELECTOR)).toHaveLength(0)
  })

  test('a signed-out visitor to a private route still lands on /login', async () => {
    renderWithAuth('/history')
    expect(await screen.findByRole('heading', { name: /welcome back|welcome to comic pile/i })).toBeInTheDocument()
    expect(screen.getByTestId('location-path')).toHaveTextContent('/login')
    expect(document.querySelector(PUBLIC_SHELL_SELECTOR)).not.toBeNull()
  })

  test('a signed-out visitor to /demo still gets the public demo layout', async () => {
    renderWithAuth('/demo')
    expect(await screen.findByRole('heading', { name: /roll once|try a sample roll/i })).toBeInTheDocument()
    expect(screen.getByTestId('demo-login-cta')).toBeInTheDocument()
    expect(document.querySelectorAll(PUBLIC_SHELL_SELECTOR)).toHaveLength(1)
  })
})

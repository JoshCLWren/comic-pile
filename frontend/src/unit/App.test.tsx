import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter, useLocation } from 'react-router-dom'
import { useEffect } from 'react'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import App, { AuthProvider, AppRoutes, useAuth } from '../App'
import type { AuthContextValue } from '../App'
import { clearAccessToken, getAccessToken } from '../services/api'
import AppErrorBoundary from '../components/AppErrorBoundary'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { NavCollapseProvider } from '../contexts/NavCollapseContext'
import { ToastProvider } from '../contexts/ToastProvider'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { readRollPendingSelection, writeRollPendingSelection } from '../state/rollPendingSelection'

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

let authContextValue: AuthContextValue | null = null
const TestAuthConsumer = ({ onAuth }: { onAuth?: (auth: AuthContextValue) => void }) => {
  const auth = useAuth()
  useEffect(() => {
    authContextValue = auth
    if (onAuth) onAuth(auth)
  }, [auth, onAuth])
  return null
}
const LocationProbe = () => {
  const location = useLocation()
  return <div data-testid="location-path">{`${location.pathname}${location.search}`}</div>
}
function renderWithAuth(initialEntry = '/') {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[initialEntry]}>
        <AuthProvider>
          <BugReportRestoreProvider>
            <ToastProvider>
              <NavCollapseProvider>
                <TestAuthConsumer />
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
function renderWithoutAuth(initialEntry = '/') {
  authMode = 'unauthenticated'
  return renderWithAuth(initialEntry)
}
function signIn() {
  authMode = 'user'
  window.__COMIC_PILE_ACCESS_TOKEN = 'fake-token'
}

test('renders retained navigation labels', async () => {
  signIn()
  renderWithAuth('/')
  // #7685 paints the signed-in frame while the session probe is pending, so a
  // navigation captured from the first paint can be torn down or hidden when
  // the lazy Roll page suspends on the auth handoff. Read the labels from the
  // settled Roll stage instead (the re-query pattern in Navigation.test.tsx).
  await screen.findByRole('button', { name: 'Roll the d6' }, { timeout: 5000 })
  const mobileNav = screen.getByRole('navigation', { name: /mobile navigation/i })
  expect(within(mobileNav).getByRole('link', { name: /roll page/i })).toBeInTheDocument()
  expect(within(mobileNav).getByRole('link', { name: /queue page/i })).toBeInTheDocument()
  expect(within(mobileNav).getByRole('link', { name: /history page/i })).toBeInTheDocument()
  expect(within(mobileNav).queryByRole('link', { name: /analytics page/i })).not.toBeInTheDocument()
})

test('throws when the auth hook is used outside its provider', () => {
  expect(() => render(<TestAuthConsumer />)).toThrow('useAuth must be used within an AuthProvider')
})

test('clears a token when login validation fails', async () => {
  authDetail = 'invalid token'
  renderWithAuth('/login')
  await waitFor(() => expect(authContextValue).not.toBeNull())
  await expect(authContextValue!.login('bad-token')).rejects.toThrow(/401/)
  expect(getAccessToken()).toBeNull()
})

test('logs in successfully and logs out without BroadcastChannel support', async () => {
  signIn()
  const originalBroadcastChannel = globalThis.BroadcastChannel
  vi.stubGlobal('BroadcastChannel', undefined)
  renderWithAuth('/login')
  await waitFor(() => expect(authContextValue).not.toBeNull())
  await act(async () => authContextValue?.login('valid-token'))
  expect(getAccessToken()).toBe('valid-token')
  act(() => authContextValue?.logout())
  expect(getAccessToken()).toBeNull()
  if (originalBroadcastChannel) vi.stubGlobal('BroadcastChannel', originalBroadcastChannel)
  else vi.unstubAllGlobals()
})

test('a new sign-in discards a persisted Roll pending selection', async () => {
  signIn()
  writeRollPendingSelection(1, { threadId: 7, issueId: 700, title: 'The Monarchy', result: 0 })
  renderWithAuth('/login')
  await waitFor(() => expect(authContextValue).not.toBeNull())
  await act(async () => authContextValue?.login('valid-token'))
  expect(readRollPendingSelection(1)).toBeNull()
})

test('mounts the application shell with landing page for unauthenticated users', async () => {
  render(<App />)
  expect(await screen.findByRole('heading', { level: 1 })).toBeInTheDocument()
})

test('ignores an auth response that arrives after the provider unmounts', async () => {
  let resolveAuth!: (value: { username: string; email: string }) => void
  heldAuth = new Promise((resolve) => { resolveAuth = resolve })
  authMode = 'held'; heldArm = true
  const view = renderWithAuth('/')
  view.unmount()
  await act(async () => resolveAuth({ username: 'late-user', email: 'late@test.com' }))
})

test('ignores an auth failure that arrives after the provider unmounts', async () => {
  let rejectAuth!: (reason?: unknown) => void
  heldAuth = new Promise((_resolve, reject) => { rejectAuth = reject })
  heldAuth.catch(() => {})
  authMode = 'held'; heldArm = true
  const view = renderWithAuth('/')
  view.unmount()
  await act(async () => {
    rejectAuth(Object.assign(new Error('late auth failure'), { isAxiosError: true, response: { status: 401 } }))
    await Promise.resolve()
  })
})

test('loads each retained authenticated lazy route', async () => {
  signIn()
  const routes: Array<[string, RegExp]> = [
    ['/queue', /^queue$/i],
    ['/history', /^history$/i],
    ['/glossary', /glossary|help/i],
    ['/thread/1', /saga/i],
  ]
  for (const [path, heading] of routes) {
    const { unmount } = renderWithAuth(path)
    await waitFor(() => expect(screen.getByRole('heading', { name: heading })).toBeInTheDocument())
    unmount()
  }
})

test.each([
  ['/help', '/glossary', /glossary|help/i],
  ['/threads/1000084', '/thread/1000084', /thread 1000084/i],
])('routes %s to the %s at %s', async (entry, location, heading) => {
  signIn()
  renderWithAuth(entry)
  await waitFor(() => expect(screen.getByRole('heading', { name: heading })).toBeInTheDocument())
  expect(screen.getByTestId('location-path')).toHaveTextContent(location)
})

test('redirects the retired analytics route to Roll', async () => {
  signIn()
  renderWithAuth('/analytics')
  expect(await screen.findByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
  expect(screen.queryByText('Analytics')).not.toBeInTheDocument()
})

test('broadcasts logout on the existing channel and closes it on unmount', async () => {
  const postMessage = vi.fn()
  const close = vi.fn()
  let channel: TestBroadcastChannel | undefined
  class TestBroadcastChannel {
    onmessage: ((event: MessageEvent) => void) | null = null
    postMessage = postMessage
    close = close
    constructor(public readonly name: string) { channel = this }
  }
  vi.stubGlobal('BroadcastChannel', TestBroadcastChannel)
  signIn()
  const { unmount } = renderWithAuth('/')
  await waitFor(() => expect(authContextValue?.isAuthenticated).toBe(true))
  // SAFETY: the handler reads only data.type, which is the field the test sets
  act(() => channel?.onmessage?.({ data: { type: 'other' } } as MessageEvent))
  expect(authContextValue?.isAuthenticated).toBe(true)
  // SAFETY: the handler reads only data.type, which is the field the test sets
  act(() => channel?.onmessage?.({ data: { type: 'logout' } } as MessageEvent))
  expect(authContextValue?.isAuthenticated).toBe(false)
  act(() => authContextValue?.logout())
  expect(postMessage).toHaveBeenCalledWith({ type: 'logout' })
  expect(close).not.toHaveBeenCalled()
  unmount()
  expect(close).toHaveBeenCalledOnce()
  vi.unstubAllGlobals()
})

describe('route guards', () => {
  test('shows landing page for unauthenticated users at root', async () => {
    renderWithAuth('/')
    expect(await screen.findByRole('heading', { level: 1 })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Roll the d6' })).not.toBeInTheDocument()
  })

  test('allows authenticated users to land on RollPage at root route', async () => {
    signIn()
    renderWithAuth('/')
    expect(await screen.findByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
    expect(screen.queryByRole('heading', { level: 1 })).toBeInTheDocument()
  })

  test('keeps the authenticated shell at root while auth is degraded instead of showing the landing page', async () => {
    authMode = 'unavailable'
    window.__COMIC_PILE_ACCESS_TOKEN = 'fake-token'
    renderWithAuth('/')
    await waitFor(() => {
      expect(authContextValue?.authState.status).toBe('service_unavailable')
    })
    await waitFor(() => {
      expect(screen.getByTestId('degraded-service-state')).toBeInTheDocument()
    })
    expect(screen.getAllByRole('button', { name: /^Roll the d6$/ })).toEqual([screen.getByTestId('main-die-3d')])
    expect(screen.queryByRole('heading', { name: /welcome to comic pile/i })).not.toBeInTheDocument()
  })

  test('allows unauthenticated users to access /login', async () => {
    renderWithAuth('/login')
    expect(await screen.findByRole('heading', { name: /welcome back|welcome to comic pile/i })).toBeInTheDocument()
  })

  test('allows unauthenticated users to access /register', async () => {
    renderWithAuth('/register')
    expect(await screen.findByRole('heading', { name: /create account/i })).toBeInTheDocument()
  })

  test('redirects authenticated users from /login to home', async () => {
    signIn()
    renderWithAuth('/login')
    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: /welcome back|welcome to comic pile/i })).not.toBeInTheDocument()
    })
    expect(await screen.findByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
  })

  test('redirects authenticated users from /register to home', async () => {
    signIn()
    renderWithAuth('/register')
    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: /create account/i })).not.toBeInTheDocument()
    })
    expect(await screen.findByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
  })
})

describe('auth state race condition regression', () => {
  beforeEach(() => {
    authContextValue = null
  })

  test('auth state updates immediately after login - no redirect loop', async () => {
    renderWithAuth('/login')
    expect(await screen.findByRole('heading', { name: /welcome back|welcome to comic pile/i })).toBeInTheDocument()
    await waitFor(() => expect(authContextValue).not.toBeNull())
    authMode = 'user'
    await act(async () => {
      if (!authContextValue) throw new Error('auth context not available')
      await authContextValue.login('test-token')
    })
    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: /welcome back|welcome to comic pile/i })).not.toBeInTheDocument()
    })
    expect(await screen.findByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
  })

  test('auth state updates immediately after register - no redirect loop', async () => {
    renderWithAuth('/register')
    expect(await screen.findByRole('heading', { name: /create account/i })).toBeInTheDocument()
    await waitFor(() => expect(authContextValue).not.toBeNull())
    authMode = 'user'
    await act(async () => {
      if (!authContextValue) throw new Error('auth context not available')
      await authContextValue.login('test-token')
    })
    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: /create account/i })).not.toBeInTheDocument()
    })
    expect(await screen.findByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
  })
})

describe('auth-loading shell handoff (issue #1245)', () => {
  test('protected routes dismiss the bootstrap footer while resuming by rendering the app-shell-ready loading state', async () => {
    let resolveAuth!: (value: { username: string; email: string }) => void
    heldAuth = new Promise((resolve) => { resolveAuth = resolve })
    authMode = 'held'; heldArm = true
    window.__COMIC_PILE_ACCESS_TOKEN = 'test-token'
    renderWithAuth('/')
    await waitFor(() => {
      expect(document.querySelector('[data-authenticated-shell]')).not.toBeNull()
    })
    const readyShell = document.querySelector('[data-app-shell-ready]')
    expect(readyShell).not.toBeNull()
    // Pending is the signed-in frame with the page's loading surface, never a
    // bare auth message or the public layout (#7685).
    expect(screen.getByRole('navigation', { name: 'Desktop navigation' })).toBeInTheDocument()
    expect(screen.queryByText(/Sign in|Log in/)).not.toBeInTheDocument()
    await act(async () => resolveAuth({ username: 'reader', email: 'reader@example.com' }))
  })

  test('public routes dismiss the bootstrap footer while resuming by rendering the app-shell-ready loading state', async () => {
    let resolveAuth!: (value: { username: string; email: string }) => void
    heldAuth = new Promise((resolve) => { resolveAuth = resolve })
    authMode = 'held'; heldArm = true
    window.__COMIC_PILE_ACCESS_TOKEN = 'test-token'
    renderWithAuth('/login')
    await waitFor(() => {
      expect(screen.getByText('Loading...')).toBeInTheDocument()
    })
    const readyShell = document.querySelector('[data-app-shell-ready]')
    expect(readyShell).not.toBeNull()
    expect(readyShell?.textContent).toContain('Loading')
    expect(screen.queryByRole('navigation', { name: /main navigation/i })).not.toBeInTheDocument()
    await act(async () => resolveAuth({ username: 'reader', email: 'reader@example.com' }))
  })
})

describe('anonymous no-token probe suppression', () => {
  test('anonymous user does not call /auth/me when no token exists', async () => {
    // The auth provider decides whether to probe /auth/me from
    // window.location.pathname, so align the global with the MemoryRouter entry.
    const originalPath = window.location.pathname
    window.history.replaceState({}, '', '/login')
    try {
      renderWithAuth('/login')
      expect(await screen.findByRole('heading', { name: /welcome back|welcome to comic pile/i })).toBeInTheDocument()
      expect(transport.calls('GET /api/v2/auth/me')).toEqual([])
    } finally {
      window.history.replaceState({}, '', originalPath || '/')
    }
  })

  test('unauthenticated users see landing page at root route', async () => {
    renderWithoutAuth('/')
    expect(await screen.findByRole('heading', { level: 1 })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Roll the d6' })).not.toBeInTheDocument()
  })

  test('SSR token injection still triggers /auth/me when in-memory token is null', async () => {
    authMode = 'user'
    window.__COMIC_PILE_ACCESS_TOKEN = 'ssr-token'
    renderWithAuth('/')
    await waitFor(() => {
      expect(screen.queryByRole('heading', { name: /welcome back|welcome to comic pile/i })).not.toBeInTheDocument()
    })
    expect(transport.calls('GET /api/v2/auth/me').length).toBeGreaterThan(0)
    expect(getAccessToken()).toBe('ssr-token')
    expect(await screen.findByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
  })
})

describe('bootstrap shell and route compatibility (issue #3242)', () => {
  beforeEach(() => {
    signIn()
  })

  test('redirects /roll compatibility route to root and renders RollPage', async () => {
    renderWithAuth('/roll')
    expect(await screen.findByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Page not found' })).not.toBeInTheDocument()
  })

  test('renders not-found page for unknown route inside an app-shell-ready subtree', async () => {
    renderWithAuth('/nonexistent-path')
    expect(await screen.findByRole('heading', { name: 'Page not found' })).toBeInTheDocument()
    const heading = screen.getByRole('heading', { name: 'Page not found' })
    expect(heading.closest('[data-app-shell-ready]')).not.toBeNull()
    expect(heading.textContent).toBe('Page not found')
  })

  test('renders not-found page for deep unknown route', async () => {
    renderWithAuth('/unknown/nested/path')
    expect(await screen.findByRole('heading', { name: 'Page not found' })).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Page not found' }).closest('[data-app-shell-ready]')).not.toBeNull()
  })

  test('renders not-found page for unknown route when unauthenticated', async () => {
    renderWithoutAuth('/nonexistent-path')
    expect(await screen.findByRole('heading', { name: 'Page not found' })).toBeInTheDocument()
    const heading = screen.getByRole('heading', { name: 'Page not found' })
    expect(heading.closest('[data-app-shell-ready]')).not.toBeNull()
    expect(heading.textContent).toBe('Page not found')
  })
})

describe('bootstrap shell removal on render error (issue #3242)', () => {
  test('error boundary fallback includes app-shell-ready', async () => {
    const ThrowError = () => {
      throw new Error('Simulated render error')
    }
    render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })}>
        <MemoryRouter initialEntries={['/']}>
          <AuthProvider>
            <BugReportRestoreProvider>
              <ToastProvider>
                <NavCollapseProvider>
                  <AppErrorBoundary>
                    <ThrowError />
                  </AppErrorBoundary>
                </NavCollapseProvider>
              </ToastProvider>
            </BugReportRestoreProvider>
          </AuthProvider>
        </MemoryRouter>
      </QueryClientProvider>,
    )
    await waitFor(() => {
      expect(screen.getByText('ComicPile needs to reconnect')).toBeInTheDocument()
    })
    const readyShell = document.querySelector('[data-app-shell-ready]')
    expect(readyShell).not.toBeNull()
    expect(readyShell?.textContent).toContain('ComicPile needs to reconnect')
  })
})

describe('slow auth recovery does not leave bootstrap shell mounted (issue #3242)', () => {
  test('auth-loading state dismisses bootstrap shell while auth resolves', async () => {
    let resolveAuth!: (value: { username: string; email: string }) => void
    heldAuth = new Promise((resolve) => { resolveAuth = resolve })
    authMode = 'held'; heldArm = true
    window.__COMIC_PILE_ACCESS_TOKEN = 'test-token'
    renderWithAuth('/')
    await waitFor(() => {
      expect(document.querySelector('[data-authenticated-shell]')).not.toBeNull()
    })
    const readyShell = document.querySelector('[data-app-shell-ready]')
    expect(readyShell).not.toBeNull()
    await act(async () => resolveAuth({ username: 'reader', email: 'reader@example.com' }))
    expect(await screen.findByRole('button', { name: 'Roll the d6' })).toBeInTheDocument()
  })
})

describe('auth-pending frame (issue #7685)', () => {
  function holdAuth(): (user: { username: string; email: string }) => void {
    let resolveAuth!: (value: { username: string; email: string }) => void
    heldAuth = new Promise((resolve) => { resolveAuth = resolve })
    authMode = 'held'; heldArm = true
    window.__COMIC_PILE_ACCESS_TOKEN = 'test-token'
    return (user) => resolveAuth(user)
  }

  /** Record the text of every subtree the DOM gains, in insertion order. */
  function recordInsertions() {
    const texts: string[] = []
    const observer = new MutationObserver((records) => {
      for (const record of records) {
        for (const node of Array.from(record.addedNodes)) {
          if (node.nodeType === Node.ELEMENT_NODE || node.nodeType === Node.TEXT_NODE) {
            texts.push(node.textContent ?? '')
          }
        }
      }
    })
    observer.observe(document.body, { subtree: true, childList: true, characterData: true })
    return { texts, stop: () => observer.disconnect() }
  }

  /** Copy only the signed-out surfaces carry; the app frame never does. */
  const SIGNED_OUT_COPY = /Sign in|Log in/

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
    expect(insertions.texts.filter(text => SIGNED_OUT_COPY.test(text))).toEqual([])
    await act(async () => resolveAuth({ username: 'reader', email: 'reader@example.com' }))
    insertions.stop()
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
    // DOM insertion order: no added subtree ever carried sign-in copy, so the
    // public layout mount count is zero.
    expect(insertions.texts.filter(text => SIGNED_OUT_COPY.test(text))).toEqual([])
  })

  test('a signed-out visitor to a private route still lands on /login', async () => {
    renderWithAuth('/history')
    expect(await screen.findByRole('heading', { name: /welcome back|welcome to comic pile/i })).toBeInTheDocument()
    expect(screen.getByTestId('location-path')).toHaveTextContent('/login')
  })

  test('a signed-out visitor to /demo still gets the public demo layout', async () => {
    renderWithAuth('/demo')
    expect(await screen.findByRole('heading', { name: /roll once|try a sample roll/i })).toBeInTheDocument()
    expect(screen.getByTestId('demo-login-cta')).toBeInTheDocument()
  })
})

test.each(['/crossovers', '/crossovers/events?group=15', '/crossovers/15', '/continuity-plans', '/continuity-plans/events?group=15', '/continuity-plans/42/edit'])('retired route %s has no replacement legacy product', async (path) => {
  signIn()
  renderWithAuth(path)
  expect(await screen.findByRole('heading', { name: 'Page not found' })).toBeInTheDocument()
})

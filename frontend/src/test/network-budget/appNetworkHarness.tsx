import { StrictMode, type ReactNode } from 'react'
import { act, render } from '../renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { QueryClient, QueryClientProvider, notifyManager } from '@tanstack/react-query'
import { AppRoutes, AuthProvider } from '../../App'
import { BugReportRestoreProvider } from '../../contexts/BugReportRestoreContext'
import { NavCollapseProvider } from '../../contexts/NavCollapseContext'
import { ToastProvider } from '../../contexts/ToastProvider'
import api, { setAccessToken } from '../../services/api'
import { routeModules } from '../../routes/routeModules'
import {
  installNetworkLedger,
  type HandlerMap,
  type LedgerHandler,
  type LedgerResponse,
  type NetworkLedger,
  type NetworkLedgerOptions,
  type RecordedRequest,
} from './requestLedger'
import { AuthStatusProbe, LocationProbe, NavigationBridge } from './appNetworkProbes'

/*
 * Deterministic lazy-route resolution. Every route chunk is imported once at
 * module load (before any test body runs), so `React.lazy` inside a test only
 * awaits an already-resolved module promise. No test depends on how long a cold
 * Vite transform takes under machine load, and nothing here is a timeout.
 */
await Promise.all(Object.values(routeModules).map(load => load()))

/*
 * TanStack Query delivers its updates through a zero-length timer by default, so
 * a turn could look settled while an update was still waiting. Deliver them as
 * microtasks, which every turn drains.
 */
notifyManager.setScheduler(queueMicrotask)

/** Hard stop for a runaway re-render loop; a failure guard, never a wait. */
const MAX_FLUSHES = 500

/** One event-loop turn: the macrotask boundary drains every pending microtask. */
async function flush(): Promise<void> {
  await act(async () => {
    await new Promise<void>(resolve => { setImmediate(resolve) })
  })
}

/** Account shape returned by `GET /api/v2/auth/me`. */
export interface HarnessUser {
  id: number
  username: string
  email?: string
  is_admin?: boolean
}

/** Authentication mode used to stub the bootstrap probe. */
export type AuthMode = 'authenticated' | 'guest'

/** Options for {@link renderAppAtRoute}. */
export interface RenderAppOptions {
  rollPage?: ReactNode
  /** Whether the bootstrap probe authenticates. Defaults to `authenticated`. */
  auth?: AuthMode
  /** Account returned by `/v2/auth/me` when authenticated. */
  user?: HarnessUser
  /** Render inside React's StrictMode to include development double-effects. */
  strictMode?: boolean
  /** Extra or overriding `METHOD path` handlers. */
  handlers?: Record<string, LedgerHandler>
  /** Response for requests without a handler. */
  defaultResponse?: LedgerResponse
}

/** Live handle returned by {@link renderAppAtRoute}. */
export interface RenderedApp {
  ledger: NetworkLedger
  queryClient: QueryClient
  /** Navigate inside the existing memory router. */
  navigate: (path: string) => Promise<void>
  /** Run a UI action and label every request it produces. */
  perform: <T>(label: string, action: () => Promise<T> | T) => Promise<T>
  /**
   * Drain the app to a fixed point: flush event-loop turns until one full turn
   * changes nothing observable (requests, in-flight count, auth status, route,
   * rendered text). Completion is a state property, not elapsed time.
   */
  settle: () => Promise<void>
  /** Flush turns until an explicit observable `condition` holds, then settle. */
  settleUntil: (condition: () => boolean, description: string) => Promise<void>
  /** Canonical request rows for one recorded window. */
  rows: (requests?: RecordedRequest[]) => string[]
  /** Router pathname + search currently rendered. */
  currentPath: () => string
}

export const TEST_USER: HarnessUser = {
  id: 7,
  username: 'harness-reader',
  email: 'harness@example.test',
}

export const OTHER_USER: HarnessUser = {
  id: 8,
  username: 'other-reader',
  email: 'other@example.test',
}

const DEMO_ROLL = {
  thread_id: 1,
  title: 'Demo Series',
  issues_remaining: 4,
  queue_position: 1,
  die_size: 20,
  result: 17,
  offset: 0,
  snoozed_count: 0,
  issue_id: 11,
  issue_number: '1',
  next_issue_id: null,
  next_issue_number: null,
  total_issues: 5,
  reading_progress: '1 / 5',
  explanation: 'Deterministic demo roll.',
}

function unauthenticated(): LedgerResponse {
  return { status: 401, data: { detail: 'Not authenticated' } }
}

/**
 * Default stubs for the public/auth surfaces this harness audits.
 *
 * Feature pages keep their own service doubles from peer-owned tests; this map
 * only answers the shared bootstrap, preferences, releases, and demo reads.
 */
export function defaultHandlers(auth: AuthMode, user: HarnessUser): HandlerMap {
  return {
    'GET /api/v2/auth/me': () => (auth === 'authenticated' ? { data: user } : unauthenticated()),
    'GET /api/v2/auth/csrf': () => ({ data: { csrf_token: 'harness-csrf' } }),
    'POST /api/v2/auth/refresh': () => (auth === 'authenticated' ? { data: { access_token: 'harness-token', refresh_token: 'harness-refresh' } } : unauthenticated()),
    'GET /api/v2/users/me/preferences': () => ({ data: { theme: 'classic', user_id: user.id } }),
    'GET /api/v2/releases': () => ({ data: { releases: [], total: 0, limit: 20, next_cursor: null } }),
    'GET /api/v2/demo-roll': () => ({ data: DEMO_ROLL }),
    // Faithful healthy Roll graph shapes: the eligible-pool projection carries
    // authoritative graph health, so Roll withholds the detailed reading-graph
    // read. The generic `{}` default omits `graph_status`, which legitimately
    // falls back to that detailed read and would pollute exact row budgets.
    'GET /api/v2/roll/eligible-issue-ids': () => ({
      data: { die: 20, thread_ids: [], issue_ids: [], pool_reason: 'ready', graph_status: 'ok' },
    }),
    'GET /api/v2/reading-graph': () => ({
      data: {
        status: 'ok',
        cycles: [],
        cyclic_issue_ids: [],
        affected_lists: [],
        affected_threads: [],
        repairs: [],
        unresolved_reference_count: 0,
        frontier_audit: null,
      },
    }),
  }
}

function createFreshQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        staleTime: 30_000,
        gcTime: 300_000,
        refetchOnWindowFocus: false,
      },
      mutations: { retry: false },
    },
  })
}

/**
 * Mount the real public/auxiliary route tree at one path.
 *
 * The real `AppRoutes` is used, so route guards, redirects, lazy pages, the
 * shared axios client, and React Query options are production code. Only the
 * terminal transport adapter is replaced by the recording ledger.
 *
 * @param path - Initial URL pathname (also mirrored into `window.location`).
 * @param options - Auth mode, StrictMode, and response overrides.
 * @returns The live ledger plus navigation/measurement helpers.
 */
export function renderAppAtRoute(path: string, options: RenderAppOptions = {}): RenderedApp {
  const auth = options.auth ?? 'authenticated'
  const user = options.user ?? TEST_USER
  // The server marks a live session with the readable hint; a guest has none.
  // Reset per render so one case's session cannot leak into the next.
  document.cookie = 'cp_session=; Path=/; Max-Age=0'
  if (auth === 'authenticated') {
    document.cookie = 'cp_session=1; Path=/; SameSite=Lax'
  }
  // Authenticated harness renders represent an already signed-in browser, so
  // boot should validate the stored bearer token rather than rotate a cookie.
  if (auth === 'authenticated') setAccessToken('harness-token')
  const queryClient = createFreshQueryClient()
  const ledgerOptions: NetworkLedgerOptions = {
    handlers: { ...defaultHandlers(auth, user), ...(options.handlers ?? {}) },
    defaultResponse: options.defaultResponse,
    initialAction: 'mount',
  }
  const ledger = installNetworkLedger(api, ledgerOptions)

  window.history.replaceState({}, '', path)

  let navigateRef: ((next: string) => void) | null = null
  const onReady = (next: (path: string) => void) => {
    navigateRef = next
  }
  let authStatus = 'checking'
  const onStatus = (status: string) => {
    authStatus = status
  }
  let currentLocation = path
  const onLocation = (location: string) => {
    currentLocation = location
  }

  const tree: ReactNode = (
    <MemoryRouter initialEntries={[path]}>
      <QueryClientProvider client={queryClient}>
        <BugReportRestoreProvider>
          <ToastProvider>
            <AuthProvider>
              <NavCollapseProvider>
                <NavigationBridge onReady={onReady} />
                <AuthStatusProbe onStatus={onStatus} />
                <LocationProbe onLocation={onLocation} />
                <AppRoutes rollPage={options.rollPage} />
              </NavCollapseProvider>
            </AuthProvider>
          </ToastProvider>
        </BugReportRestoreProvider>
      </QueryClientProvider>
    </MemoryRouter>
  )

  render(options.strictMode ? <StrictMode>{tree}</StrictMode> : tree)

  const fingerprint = (): string =>
    [
      ledger.requests().length,
      ledger.pending(),
      authStatus,
      currentLocation,
      document.body.textContent ?? '',
    ].join('\u0000')

  const isQuiet = (): boolean =>
    authStatus !== 'checking' &&
    !document.body.textContent?.includes('Loading page...') &&
    ledger.pending() === 0

  const settle = async (): Promise<void> => {
    let previous = fingerprint()
    for (let turn = 0; turn < MAX_FLUSHES; turn += 1) {
      await flush()
      const current = fingerprint()
      if (current === previous && isQuiet()) return
      previous = current
    }
    throw new Error(
      `app did not reach a fixed point in ${MAX_FLUSHES} flushes (auth=${authStatus}, pending=${ledger.pending()})`,
    )
  }

  const settleUntil = async (condition: () => boolean, description: string): Promise<void> => {
    for (let turn = 0; turn < MAX_FLUSHES && !condition(); turn += 1) {
      await flush()
    }
    if (!condition()) {
      throw new Error(`condition never held: ${description}`)
    }
    await settle()
  }

  return {
    ledger,
    queryClient,
    navigate: async next => {
      ledger.beginAction(`navigate:${next}`)
      await act(async () => {
        navigateRef?.(next)
        await Promise.resolve()
      })
      await settle()
    },
    perform: async <T,>(label: string, action: () => Promise<T> | T): Promise<T> => {
      ledger.beginAction(label)
      let result: T
      await act(async () => {
        result = await action()
      })
      await settle()
      return result!
    },
    settle,
    settleUntil,
    rows: requests => {
      const counts: Record<string, number> = {}
      for (const request of requests ?? ledger.requests()) {
        counts[request.url] = (counts[request.url] ?? 0) + 1
      }
      return Object.entries(counts)
        .sort(([left], [right]) => left.localeCompare(right))
        .map(([url, count]) => `${url} x${count}`)
    },
    currentPath: () => currentLocation,
  }
}

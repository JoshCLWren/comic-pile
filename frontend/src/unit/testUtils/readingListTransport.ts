import api from '../../services/api'
import {
  installNetworkLedger,
  type HandlerMap,
  type NetworkLedger,
  type RecordedRequest,
} from '../../test/network-budget/requestLedger'

/**
 * Faithful network double for Reading List editor tests (#2407).
 *
 * The real service singletons and the real axios interceptor pipeline run;
 * only the terminal transport is replaced. Tests serve responses by
 * `METHOD /api/path` and assert on the requests the editor actually sent,
 * instead of replacing service modules with `vi.mock`.
 */
export interface ReadingListTransport {
  /** Mutable handler table; tests may add or replace entries per case. */
  handlers: HandlerMap
  /** Underlying request ledger. */
  ledger: NetworkLedger
  /** Requests sent to one `METHOD /api/path`, in order. */
  calls: (key: string) => RecordedRequest[]
  /** Put the app's original axios adapter back. */
  restore: () => void
}

/**
 * Install the transport on the app's axios client.
 *
 * @param handlers - Initial responses keyed by `METHOD /api/path`.
 * @returns The transport for serving and assertions.
 */
export function installReadingListTransport(handlers: HandlerMap = {}): ReadingListTransport {
  const original = api.defaults.adapter
  // The axios request interceptor fetches a CSRF token before unsafe methods;
  // answer it so a missing test stub is the only unhandled request.
  // The Custom CBL builder also reads the reader's preferred default list mode
  // on mount (#7229); answer it with the unset-default shape for the same
  // reason. Suites may override either entry through `handlers`.
  const served: HandlerMap = {
    'GET /api/v2/auth/csrf': () => ({ data: { csrf_token: 'reading-list-csrf' } }),
    'GET /api/v2/users/me/preferences': () => ({
      data: { user_id: 1, default_reading_list_mode: 'strict' },
    }),
    ...handlers,
  }
  // Every Thread detail surface mounts the Follow-releases action (#7406),
  // which reads GET /v2/threads/{id}/release-follow. Answer any thread as
  // not eligible so the button renders nothing unless a suite stubs it.
  const followPath = /^\/api\/v2\/threads\/(\d+)\/release-follow$/
  const metronFactsPath = /^\/api\/v2\/issues\/(\d+)\/metron$/
  const routed: HandlerMap = new Proxy(served, {
    get: (target, key: string) => {
      if (key in target) return target[key]
      if (!key.startsWith('GET ')) return undefined
      const path = key.slice(4)
      const match = followPath.exec(path)
      if (match) {
        return () => ({
          data: {
            thread_id: Number(match[1]),
            eligible: false,
            following: false,
            follow_id: null,
            external_identity_id: null,
            provider_volume_id: null,
            provider_title: null,
            enabled: false,
          },
        })
      }
      // Comic details optionally read Metron facts (#7808); default to none so
      // suites that mount ComicIdentity need not stub an unrelated fact source.
      if (metronFactsPath.test(path)) return () => ({ data: null })
      return undefined
    },
  })
  const ledger = installNetworkLedger(api, { handlers: routed })
  return {
    handlers: served,
    ledger,
    calls: key => ledger.requests().filter(request => `${request.method} ${request.path}` === key),
    restore: () => {
      api.defaults.adapter = original
    },
  }
}

/**
 * Read a recorded JSON request body back as the payload the editor built.
 *
 * @param request - A request recorded by the transport.
 * @returns The parsed payload.
 */
export function jsonBody<T>(request: RecordedRequest): T {
  // SAFETY: axios serialized this payload from the typed service call under test; the caller names that type.
  return JSON.parse(request.body ?? 'null') as T
}

/** Summary row the list index returns for one owned Reading List. */
export function listSummary(list: {
  id: number
  name: string
  description?: string | null
  mode: string
  issue_count: number
  updated_at: string
}) {
  return {
    id: list.id,
    name: list.name,
    description: list.description ?? null,
    mode: list.mode,
    issue_count: list.issue_count,
    updated_at: list.updated_at,
  }
}

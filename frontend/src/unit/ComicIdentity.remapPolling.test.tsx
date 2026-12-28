import { act, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactElement, ReactNode } from 'react'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import type { AxiosAdapter } from 'axios'
import api from '../services/api'
import type { ComicVineIssueIntelligence, MetadataRefreshResponse } from '../services/api-comicvine'
import { ComicIdentity } from '../pages/RollPage/components/ComicIdentity'
import {
  installNetworkLedger,
  type HandlerMap,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const toast = createToastSpy()

function ToastWrapper({ children }: { children: ReactNode }) {
  return <ToastContextSpy value={toast}>{children}</ToastContextSpy>
}

function renderWithToast(ui: ReactElement) {
  return render(ui, { wrapper: ToastWrapper })
}

const originalAdapter = api.defaults.adapter
const INTELLIGENCE = /^\/api\/v2\/issues\/(\d+)\/comicvine$/
const AFFINITY = /^\/api\/v2\/issues\/(\d+)\/affinity$/
const METRON = /^\/api\/v2\/issues\/(\d+)\/metron$/
const REFRESH = /^\/api\/v2\/comicvine\/issues\/(\d+)\/metadata:refresh$/

let ledger: NetworkLedger
/** The ComicVine intelligence each issue serves. */
let intelligenceFor: (issueId: number) => ComicVineIssueIntelligence
/** The metadata refresh answer each issue serves. */
let refreshFor: (issueId: number) => MetadataRefreshResponse
/** Refresh responses held back until the test releases them, keyed by issue id. */
let heldRefreshes: Map<number, () => void>
let holdRefreshFor: Set<number>

function issueIdOf(path: string, pattern: RegExp): number {
  return Number(pattern.exec(path)?.[1])
}

/** Issue ids of the requests sent to one endpoint, in order. */
function sentTo(pattern: RegExp): number[] {
  return ledger.requests()
    .filter((request) => pattern.test(request.path))
    .map((request) => issueIdOf(request.path, pattern))
}

function installTransport() {
  heldRefreshes = new Map()
  holdRefreshFor = new Set()
  // Per-issue paths cannot be listed ahead of time, so the handler map
  // answers by pattern; anything else stays unhandled and fails the test.
  const handlers = new Proxy<HandlerMap>({}, {
    get: (_target, key) => {
      // Symbol keys (from inspection) split into no method and match nothing.
      const [method, path = ''] = String(key).split(' ')
      if (method === 'GET' && INTELLIGENCE.test(path)) {
        return () => ({ data: intelligenceFor(issueIdOf(path, INTELLIGENCE)) })
      }
      if (method === 'GET' && METRON.test(path)) {
        return () => ({ data: null })
      }
      if (method === 'POST' && REFRESH.test(path)) {
        return () => ({ data: refreshFor(issueIdOf(path, REFRESH)) })
      }
      if (method === 'GET' && AFFINITY.test(path)) {
        // Affinity panel (#7023): no rated history in these fixtures.
        return () => ({
          data: {
            issue_id: issueIdOf(path, AFFINITY),
            status: 'insufficient_history',
            estimate: 3.5,
            personal_mean: null,
            model: 'fallback_equal_namespaces',
            single_namespace: null,
            history_rows: 0,
            ignored_rows: 0,
            matching_evidence_issues: 0,
            known_feature_count: 0,
            target_feature_count: 0,
            coverage: 0,
            matched_display_labels: [],
            coefficients: [],
            contributions: [],
            backtest: {
              status: 'insufficient_history',
              model: 'fallback_equal_namespaces',
              single_namespace: null,
              validation_mae: null,
              validation_rmse: null,
              test_mae: null,
              test_rmse: null,
              train_rows: 0,
              validation_rows: 0,
              test_rows: 0,
              usable_rows: 0,
            },
          },
        })
      }
      return undefined
    },
  })
  ledger = installNetworkLedger(api, { handlers })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = async (config) => {
    const response = ledgerAdapter(config)
    const path = new URL(api.getUri(config), 'http://test').pathname
    if (REFRESH.test(path) && holdRefreshFor.has(issueIdOf(path, REFRESH))) {
      await new Promise<void>((release) => { heldRefreshes.set(issueIdOf(path, REFRESH), release) })
    }
    return response
  }
}

function intelligence(overrides: Partial<ComicVineIssueIntelligence> = {}) {
  return {
    comicvine_issue_id: '1',
    comicvine_url: null,
    series_name: 'Test Series',
    series_id: 1,
    issue_number: '1',
    name: 'Test Issue',
    description: null,
    image_url: null,
    cover_date: null,
    store_date: null,
    creators: [],
    story_arcs: [],
    metadata_status: 'refresh_pending',
    refresh_retry_after_seconds: null,
    ...overrides,
  }
}

describe('ComicIdentity remapped issue metadata (#5841)', () => {
  beforeEach(() => {
    intelligenceFor = () => intelligence()
    refreshFor = (issueId) => ({
      issue_id: issueId, refreshed: false, comicvine_issue_id: String(issueId),
      outcome: 'provider_unavailable', retry_after_seconds: null, provider_status: null,
    })
    installTransport()
  })

  afterEach(() => {
    vi.useRealTimers()
    expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  it('has no poll timer: a stored pending/running state never refetches on its own', async () => {
    vi.useFakeTimers()
    intelligenceFor = () => intelligence({
      metadata_status: 'refresh_pending',
      refresh_retry_after_seconds: null,
    })

    const { unmount } = renderWithToast(<ComicIdentity issueId={1} />)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })

    expect(screen.getByTestId('creator-status-not_hydrated')).toBeInTheDocument()
    expect(screen.queryByTestId('creator-status-hydrating')).not.toBeInTheDocument()
    expect(sentTo(INTELLIGENCE)).toEqual([1])

    await act(async () => {
      await vi.advanceTimersByTimeAsync(60_000)
    })
    expect(sentTo(INTELLIGENCE)).toEqual([1])
    expect(sentTo(REFRESH)).toEqual([])

    unmount()
  })

  it('replaces identity A with B without a stale retry or a late refetch', async () => {
    holdRefreshFor.add(1)
    refreshFor = () => ({ issue_id: 1, refreshed: true, comicvine_issue_id: 'A', outcome: 'complete', retry_after_seconds: null, provider_status: null })
    intelligenceFor = (issueId) =>
      issueId === 1
        ? intelligence({ comicvine_issue_id: 'A' })
        : intelligence({
          comicvine_issue_id: 'B',
          metadata_status: 'complete',
          creators: [{ name: 'Writer B', roles: ['writer'] }],
        })

    const { rerender } = renderWithToast(<ComicIdentity issueId={1} />)
    await waitFor(() => expect(screen.getByTestId('creator-status-not_hydrated')).toBeInTheDocument())

    fireEvent.click(screen.getByRole('button', { name: 'Retry refresh' }))
    await waitFor(() => expect(sentTo(REFRESH)).toEqual([1]))
    expect(screen.getByTestId('creator-status-hydrating')).toBeInTheDocument()

    // The reader remaps to B while A's retry is still in flight.
    rerender(<ComicIdentity issueId={2} />)
    await waitFor(() => expect(screen.getByText('Writer B')).toBeInTheDocument())

    await act(async () => {
      heldRefreshes.get(1)?.()
    })

    // A's late success must not trigger a refetch or repaint B's credits.
    await waitFor(() => expect(screen.queryByTestId('creator-status-hydrating')).not.toBeInTheDocument())
    expect(sentTo(INTELLIGENCE)).toEqual([1, 2])
    expect(screen.getByText('Writer B')).toBeInTheDocument()
    expect(screen.queryByText('Writer A')).not.toBeInTheDocument()
  })

  it('accepts an explicit Retry for B while A is still in flight', async () => {
    holdRefreshFor.add(1)
    refreshFor = (issueId) =>
      issueId === 1
        ? { issue_id: 1, refreshed: true, comicvine_issue_id: 'A', outcome: 'complete', retry_after_seconds: null, provider_status: null }
        : { issue_id: 2, refreshed: true, comicvine_issue_id: 'B', outcome: 'no_credits', retry_after_seconds: null, provider_status: null }
    intelligenceFor = (issueId) => intelligence({
      comicvine_issue_id: issueId === 1 ? 'A' : 'B',
      metadata_status: 'refresh_pending',
    })

    const { rerender } = renderWithToast(<ComicIdentity issueId={1} />)
    await waitFor(() => expect(screen.getByTestId('creator-status-not_hydrated')).toBeInTheDocument())

    fireEvent.click(screen.getByRole('button', { name: 'Retry refresh' }))
    await waitFor(() => expect(sentTo(REFRESH)).toEqual([1]))

    // Remap to B while A's request is still pending, then retry B immediately.
    // A's stale single-flight flag must not swallow B's explicit click.
    rerender(<ComicIdentity issueId={2} />)
    await waitFor(() => expect(screen.getByTestId('creator-status-not_hydrated')).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'Retry refresh' }))
    await waitFor(() => expect(sentTo(REFRESH)).toEqual([1, 2]))

    await act(async () => {
      heldRefreshes.get(1)?.()
    })

    await waitFor(() => expect(screen.getByTestId('creator-status-no_credits')).toBeInTheDocument())
    expect(sentTo(REFRESH)).toEqual([1, 2])
    expect(screen.getByLabelText('Test Issue')).toBeInTheDocument()
  })
})

import { act, StrictMode, useCallback, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import api from '../services/api'
import type {
  ComicVineIssueIntelligence,
  MetadataRefreshResponse,
} from '../services/api-comicvine'
import { useComicVineMetadataHydration } from '../hooks/useComicVineMetadataHydration'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const REFRESH = 'POST /api/v2/comicvine/issues/1/metadata:refresh'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let refreshAnswer: MetadataRefreshResponse

function refreshCalls() {
  return ledger.requests().filter(request => `${request.method} ${request.path}` === REFRESH)
}

function intelligence(metadataStatus: string): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: '100',
    comicvine_url: 'https://comicvine.example/100',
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
    metadata_status: metadataStatus,
    refresh_retry_after_seconds: null,
  }
}

function response(
  overrides: Partial<MetadataRefreshResponse> = {},
): MetadataRefreshResponse {
  return {
    issue_id: 1,
    refreshed: true,
    comicvine_issue_id: '100',
    outcome: 'complete',
    retry_after_seconds: null,
    ...overrides,
  }
}

interface HarnessProps {
  initialMetadata: ComicVineIssueIntelligence
  refetchIntelligence: () => Promise<ComicVineIssueIntelligence | null>
}

function HydrationHarness({ initialMetadata, refetchIntelligence }: HarnessProps) {
  // Mirrors useComicVineIssueIntelligence: an awaitable refetch that feeds the
  // freshly read exact-issue metadata back into the hook.
  const [metadata, setMetadata] = useState(initialMetadata)
  const refetch = useCallback(async () => {
    const next = await refetchIntelligence()
    if (next) setMetadata(next)
    return next
  }, [refetchIntelligence])
  const state = useComicVineMetadataHydration({
    issueId: 1,
    metadata,
    refetchIntelligence: refetch,
  })
  return (
    <div>
      <span data-testid="presentation">{state.presentation ?? 'none'}</span>
      <span data-testid="hydrating">{String(state.isHydrating)}</span>
      <span data-testid="message">{state.message ?? ''}</span>
      <button type="button" data-testid="retry" onClick={() => void state.retry()}>
        Retry refresh
      </button>
    </div>
  )
}

let liveRoot: Root | null = null
let liveContainer: HTMLElement | null = null
let priorActEnvironment: boolean | undefined

/**
 * Mount with createRoot rather than RTL's render: RTL wraps the initial render
 * in act, which collapses React StrictMode's setup/cleanup/setup double-invoke
 * and hides the mountedRef regression this suite guards (#5841).
 */
async function mountStrict(
  initialMetadata: ComicVineIssueIntelligence,
  refetchIntelligence: () => Promise<ComicVineIssueIntelligence | null>,
) {
  const container = document.createElement('div')
  document.body.appendChild(container)
  liveContainer = container
  const root = createRoot(container)
  liveRoot = root
  await act(async () => {
    root.render(
      <StrictMode>
        <HydrationHarness
          initialMetadata={initialMetadata}
          refetchIntelligence={refetchIntelligence}
        />
      </StrictMode>,
    )
  })
}

/** Drain promise continuations instead of a 0ms sleep (#7152); the hydration chain is promise-only, so rounds settle it. */
async function settle() {
  for (let round = 0; round < 10; round += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

function presentation() {
  return document.querySelector('[data-testid="presentation"]')?.textContent
}

function hydrating() {
  return document.querySelector('[data-testid="hydrating"]')?.textContent
}

function message() {
  return document.querySelector('[data-testid="message"]')?.textContent
}

async function clickRetry() {
  const button = document.querySelector('[data-testid="retry"]')
  expect(button).not.toBeNull()
  await act(async () => {
    button?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })
}

describe('ComicVine hydration under real StrictMode effects (#5841)', () => {
  beforeEach(() => {
    refreshAnswer = response()
    ledger = installNetworkLedger(api, {
      handlers: { [REFRESH]: () => ({ data: refreshAnswer }) },
    })
    // SAFETY: React declares IS_REACT_ACT_ENVIRONMENT as an optional boolean on globalThis; this reads that declared flag.
    priorActEnvironment = (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT
    ; // SAFETY: globalThis is a writable record for React's optional IS_REACT_ACT_ENVIRONMENT flag, so assigning a boolean is valid.
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true
  })

  afterEach(() => {
    const root = liveRoot
    liveRoot = null
    if (root) {
      act(() => root.unmount())
    }
    liveContainer?.remove()
    liveContainer = null
    ; // SAFETY: priorActEnvironment is the boolean|undefined value captured in beforeEach; restoring it preserves the ambient flag type.
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = priorActEnvironment
    expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  it.each(['not_deep_fetched', 'needs_hydration'] as const)('settles automatic hydration for %s instead of leaving a permanent hydrating state', async (status) => {
    refreshAnswer = response({ outcome: 'complete' })
    const metadata = intelligence(status)

    await mountStrict(metadata, async () => metadata)
    await settle()

    expect(refreshCalls()).toHaveLength(1)
    expect(hydrating()).toBe('false')
    // A `complete` outcome renders its own truthful success copy instead of
    // falling through to the generic stored "not hydrated" fallback.
    expect(presentation()).toBe('complete')
  })

  it('settles an explicit Retry to its terminal outcome after StrictMode remount', async () => {
    refreshAnswer = response({ outcome: 'no_credits' })
    const metadata = intelligence('refresh_pending')

    await mountStrict(metadata, async () => metadata)
    await clickRetry()
    await settle()

    expect(refreshCalls()).toHaveLength(1)
    expect(hydrating()).toBe('false')
    expect(presentation()).toBe('no_credits')
    expect(message()).toBe('ComicVine currently has no creator credits')
  })

  it('lets the scoped re-read describe an older refreshed response with no outcome field', async () => {
    refreshAnswer = response({ outcome: undefined })
    const hydrated = intelligence('deep_fetched_no_credits')

    await mountStrict(intelligence('refresh_pending'), async () => hydrated)
    await clickRetry()
    await settle()

    expect(hydrating()).toBe('false')
    expect(presentation()).toBe('no_credits')
    expect(message()).toContain('ComicVine currently has no creator credits')
  })
})

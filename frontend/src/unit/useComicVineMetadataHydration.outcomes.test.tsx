import { act, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ComicVineMetadataStatus from '../components/ComicVineMetadataStatus'
import { useComicVineMetadataHydration } from '../hooks/useComicVineMetadataHydration'
import type {
  ComicVineHydrationOutcome,
  ComicVineIssueIntelligence,
  MetadataRefreshResponse,
} from '../services/api-comicvine'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const REFRESH = 'POST /api/v2/comicvine/issues/1/metadata:refresh'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let refreshAnswer: MetadataRefreshResponse

function refreshCalls() {
  return ledger.requests().filter(request => `${request.method} ${request.path}` === REFRESH)
}

function intelligence(overrides: Partial<ComicVineIssueIntelligence> = {}): ComicVineIssueIntelligence {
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
    // Exercise an explicit retry after a failure, independent of automatic open hydration.
    metadata_status: 'needs_hydration',
    refresh_retry_after_seconds: null,
    ...overrides,
  }
}

function response(
  outcome: ComicVineHydrationOutcome,
  retryAfterSeconds: number | null = null,
): MetadataRefreshResponse {
  return {
    issue_id: 1,
    refreshed: outcome === 'complete' || outcome === 'no_credits',
    comicvine_issue_id: '100',
    outcome,
    retry_after_seconds: retryAfterSeconds,
    provider_status: null,
  }
}

interface PanelProps {
  metadata: ComicVineIssueIntelligence
}

function HydrationPanel({ metadata }: PanelProps) {
  const state = useComicVineMetadataHydration({
    issueId: 1,
    metadata,
    refetchIntelligence: async () => metadata,
  })
  return (
    <div>
      <span data-testid="retry-locked">{String(state.retryLocked)}</span>
      <ComicVineMetadataStatus state={state} />
    </div>
  )
}

interface OutcomeCase {
  outcome: ComicVineHydrationOutcome
  presentation: string
  copy: string
}

const OUTCOME_CASES: OutcomeCase[] = [
  {
    outcome: 'complete',
    presentation: 'complete',
    copy: 'Creator credits refresh completed.',
  },
  {
    outcome: 'no_credits',
    presentation: 'no_credits',
    copy: 'ComicVine currently has no creator credits',
  },
  {
    outcome: 'not_confirmed',
    presentation: 'not_confirmed',
    copy: 'No confirmed ComicVine issue is matched to this comic. Match it to continue.',
  },
  {
    outcome: 'provider_not_configured',
    presentation: 'provider_not_configured',
    copy: 'ComicVine credentials are not configured on this server.',
  },
  {
    outcome: 'provider_unavailable',
    presentation: 'unavailable',
    copy: 'ComicVine is unavailable right now. Your ComicVine match is safe — try again.',
  },
  {
    outcome: 'rate_limited',
    presentation: 'rate_limited',
    copy: 'ComicVine rate limited this request. Try again in 30s.',
  },
  {
    outcome: 'timeout',
    presentation: 'timeout',
    copy: 'ComicVine did not answer in time. Your ComicVine match is safe — try again.',
  },
  {
    outcome: 'invalid_response',
    presentation: 'invalid_response',
    copy: 'ComicVine returned an invalid response. Try again.',
  },
  {
    outcome: 'persist_failed',
    presentation: 'persist_failed',
    copy: 'The refreshed credits could not be saved on this server. Your ComicVine match is safe — try again.',
  },
]

describe('ComicVine hydration outcome copy and explicit Retry (#5923)', () => {
  beforeEach(() => {
    refreshAnswer = response('complete')
    ledger = installNetworkLedger(api, {
      handlers: {
        [REFRESH]: () => ({ data: refreshAnswer }),
      },
    })
  })

  afterEach(() => {
    vi.useRealTimers()
    expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  it('renders a distinct, truthful status for every terminal outcome', async () => {
    // The vocabulary must not collapse two outcomes onto one shared copy.
    expect(new Set(OUTCOME_CASES.map((testCase) => testCase.copy)).size).toBe(OUTCOME_CASES.length)
    expect(new Set(OUTCOME_CASES.map((testCase) => testCase.presentation)).size).toBe(
      OUTCOME_CASES.length,
    )

    for (const testCase of OUTCOME_CASES) {
      refreshAnswer = response(testCase.outcome, testCase.outcome === 'rate_limited' ? 30 : null)
      const metadata = intelligence()
      const { unmount } = render(<HydrationPanel metadata={metadata} />)
      await act(async () => {
        fireEvent.click(screen.getByTestId('creator-metadata-retry'))
      })
      await waitFor(() => {
        expect(screen.getByTestId(`creator-status-${testCase.presentation}`)).toHaveTextContent(
          testCase.copy,
        )
      })
      unmount()
    }
  })

  it('honours the provider delay before Retry can be used again', async () => {
    vi.useFakeTimers()
    refreshAnswer = response('rate_limited', 45)
    const metadata = intelligence()
    render(<HydrationPanel metadata={metadata} />)

    await act(async () => {
      fireEvent.click(screen.getByTestId('creator-metadata-retry'))
    })
    expect(refreshCalls()).toHaveLength(1)

    const locked = screen.getByTestId('creator-metadata-retry')
    expect(locked).toBeDisabled()
    expect(locked).toHaveTextContent('Retry in 45s')
    expect(screen.getByTestId('creator-status-rate_limited')).toHaveTextContent('Try again in 45s.')
    expect(screen.getByTestId('retry-locked')).toHaveTextContent('true')

    // A second click during the cooldown cannot issue another request.
    fireEvent.click(locked)
    await act(async () => {
      await Promise.resolve()
    })
    expect(refreshCalls()).toHaveLength(1)

    // One second short of the delay: still unavailable.
    await act(async () => {
      vi.advanceTimersByTime(44_000)
    })
    expect(screen.getByTestId('creator-metadata-retry')).toBeDisabled()

    // The delay elapsed: the button is usable again, but no retry was scheduled.
    await act(async () => {
      vi.advanceTimersByTime(1_000)
    })
    const unlocked = screen.getByTestId('creator-metadata-retry')
    expect(unlocked).toBeEnabled()
    expect(unlocked).toHaveTextContent('Retry refresh')
    expect(refreshCalls()).toHaveLength(1)

    refreshAnswer = response('no_credits')
    await act(async () => {
      fireEvent.click(unlocked)
    })
    expect(refreshCalls()).toHaveLength(2)
  })

  it('never issues a refresh without a currently confirmed identity', async () => {
    render(<HydrationPanel metadata={intelligence({ comicvine_issue_id: undefined })} />)
    await act(async () => {
      fireEvent.click(screen.getByTestId('creator-metadata-retry'))
    })
    expect(refreshCalls()).toEqual([])
  })
})

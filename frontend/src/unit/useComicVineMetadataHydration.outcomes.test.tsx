import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ComicVineMetadataStatus from '../components/ComicVineMetadataStatus'
import { useComicVineMetadataHydration } from '../hooks/useComicVineMetadataHydration'
import type {
  ComicVineHydrationOutcome,
  ComicVineIssueIntelligence,
  MetadataRefreshResponse,
} from '../services/api-comicvine'
import { comicVineApi } from '../services/api-comicvine'

vi.mock('../services/api-comicvine', async () => {
  const actual = await vi.importActual<typeof import('../services/api-comicvine')>(
    '../services/api-comicvine',
  )
  return {
    ...actual,
    comicVineApi: {
      getIssueIntelligence: vi.fn(),
      importIssue: vi.fn(),
      refreshMetadata: vi.fn(),
    },
  }
})

const refreshMetadata = vi.mocked(comicVineApi.refreshMetadata)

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
    // needs_hydration is the server's explicit user-Retry signal: it never
    // auto-hydrates but always offers one explicit Retry button.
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
    copy: 'No confirmed ComicVine issue is mapped to this comic. Map it to continue.',
  },
  {
    outcome: 'provider_not_configured',
    presentation: 'provider_not_configured',
    copy: 'ComicVine credentials are not configured on this server.',
  },
  {
    outcome: 'provider_unavailable',
    presentation: 'unavailable',
    copy: 'ComicVine is unavailable right now. Your mapping is safe — try again.',
  },
  {
    outcome: 'rate_limited',
    presentation: 'rate_limited',
    copy: 'ComicVine rate limited this request. Try again in 30s.',
  },
  {
    outcome: 'timeout',
    presentation: 'timeout',
    copy: 'ComicVine did not answer in time. Your mapping is safe — try again.',
  },
  {
    outcome: 'invalid_response',
    presentation: 'invalid_response',
    copy: 'ComicVine returned an invalid response. Try again.',
  },
  {
    outcome: 'persist_failed',
    presentation: 'persist_failed',
    copy: 'The refreshed credits could not be saved on this server. Your mapping is safe — try again.',
  },
]

describe('ComicVine hydration outcome copy and explicit Retry (#5923)', () => {
  beforeEach(() => {
    refreshMetadata.mockReset()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('renders a distinct, truthful status for every terminal outcome', async () => {
    // The vocabulary must not collapse two outcomes onto one shared copy.
    expect(new Set(OUTCOME_CASES.map((testCase) => testCase.copy)).size).toBe(OUTCOME_CASES.length)
    expect(new Set(OUTCOME_CASES.map((testCase) => testCase.presentation)).size).toBe(
      OUTCOME_CASES.length,
    )

    for (const testCase of OUTCOME_CASES) {
      refreshMetadata.mockResolvedValueOnce(
        response(testCase.outcome, testCase.outcome === 'rate_limited' ? 30 : null),
      )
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
    refreshMetadata.mockResolvedValue(response('rate_limited', 45))
    const metadata = intelligence()
    render(<HydrationPanel metadata={metadata} />)

    await act(async () => {
      fireEvent.click(screen.getByTestId('creator-metadata-retry'))
    })
    expect(refreshMetadata).toHaveBeenCalledTimes(1)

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
    expect(refreshMetadata).toHaveBeenCalledTimes(1)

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
    expect(refreshMetadata).toHaveBeenCalledTimes(1)

    refreshMetadata.mockResolvedValue(response('no_credits'))
    await act(async () => {
      fireEvent.click(unlocked)
    })
    expect(refreshMetadata).toHaveBeenCalledTimes(2)
  })

  it('never issues a refresh without a currently confirmed identity', async () => {
    render(<HydrationPanel metadata={intelligence({ comicvine_issue_id: undefined })} />)
    await act(async () => {
      fireEvent.click(screen.getByTestId('creator-metadata-retry'))
    })
    expect(refreshMetadata).not.toHaveBeenCalled()
  })
})

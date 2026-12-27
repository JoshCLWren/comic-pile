/**
 * Roll provenance on the rating result card (issue #3126).
 *
 * The reported defect: after rolling, the result card showed the picked series
 * but never which die face won or where that series sat in the queue, forcing
 * the reader to count the face-mapping list by hand. These cases pin the
 * result-card surface that closes that loop.
 */
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { RatingThread } from '../pages/RollPage/types'
import { ComicPillar } from '../pages/RollPage/components/ComicPillar'
import api from '../services/api'
import type { IssueIdentityResponse } from '../services/api-comicvine'
import type { EffectiveTagsResponse } from '../services/api-tags'
import { queryClient } from '../query/queryClient'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

/** The rolled issue has no ComicVine identity, metadata or tags yet. */
const identity: IssueIdentityResponse = {
  issue_id: 77,
  thread_id: 7,
  thread_title: 'Stormwatch Vol. 1',
  has_confirmed_identity: false,
  comicvine_issue_id: null,
  confirmed_mappings: [],
  candidate_mappings: [],
  has_unresolved: false,
}
const noTags: EffectiveTagsResponse = {
  target_type: 'issue',
  target_id: 77,
  direct_tags: [],
  effective_tags: [],
}

function rolledThread(overrides: Partial<RatingThread> = {}): RatingThread {
  return {
    id: 7,
    title: 'Stormwatch Vol. 1',
    issues_remaining: 5,
    queue_position: 5,
    total_issues: 12,
    reading_progress: '58.33',
    issue_id: 77,
    issue_number: '43',
    next_issue_id: 77,
    next_issue_number: '43',
    last_rolled_result: 14,
    last_rolled_die_size: 20,
    ...overrides,
  }
}

function renderResultCard(thread: RatingThread | null) {
  return render(
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <ComicPillar activeRatingThread={thread} onRefreshThread={vi.fn()} />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('Roll result provenance on the result card (#3126)', () => {
  beforeEach(() => {
    queryClient.clear()
    ledger = installNetworkLedger(api, {
      handlers: {
        // An owned issue with no ComicVine mapping answers null, not 404.
        'GET /api/v2/issues/77/comicvine': () => ({ data: null }),
        'GET /api/v2/comicvine/issues/77/identity': () => ({ data: identity }),
        'GET /api/v2/tags/effective/issues/77': () => ({ data: noTags }),
        // Affinity panel (#7023): no rated history in these fixtures.
        'GET /api/v2/issues/77/affinity': () => ({
          data: {
            issue_id: 77, status: 'insufficient_history', estimate: 3.5, personal_mean: null,
            model: 'fallback_equal_namespaces', single_namespace: null,
            history_rows: 0, ignored_rows: 0, matching_evidence_issues: 0,
            known_feature_count: 0, target_feature_count: 0, coverage: 0,
            matched_display_labels: [], coefficients: [], contributions: [],
            backtest: {
              status: 'insufficient_history', model: 'fallback_equal_namespaces',
              single_namespace: null, validation_mae: null, validation_rmse: null,
              test_mae: null, test_rmse: null, train_rows: 0, validation_rows: 0,
              test_rows: 0, usable_rows: 0,
            },
          },
        }),
      },
    })
  })

  afterEach(() => {
    expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
    queryClient.clear()
  })

  it('names the winning face and the queue position of the picked series', async () => {
    renderResultCard(rolledThread())

    const result = await screen.findByTestId('comic-roll-result')
    expect(result.textContent).toBe('Rolled 14 of d20 · #5 in My Comics')

    // The provenance belongs to this card: it reads before the title it explains.
    const title = screen.getByTestId('comic-header-title')
    expect(
      result.compareDocumentPosition(title) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy()
  })

  it('drops the queue segment when the payload carries no position', async () => {
    renderResultCard(rolledThread({ queue_position: 0, last_rolled_die_size: 6 }))

    const result = await screen.findByTestId('comic-roll-result')
    expect(result.textContent).toBe('Rolled 14 of d6')
    expect(result.textContent).not.toContain('queue')
  })

  it.each([0, 5])('labels a manual pick without inventing a die roll (queue %s)', async (position) => {
    renderResultCard(rolledThread({ last_rolled_result: 0, queue_position: position }))
    const result = await screen.findByTestId('comic-roll-result')
    expect(result).toHaveTextContent(position > 0 ? 'Picked manually · #5 in My Comics' : 'Picked manually')
    expect(result).not.toHaveTextContent('Rolled')
  })

  it('stays silent when the card was not produced by a roll', async () => {
    renderResultCard(rolledThread({ last_rolled_result: null }))

    expect(screen.queryByTestId('comic-roll-result')).toBeNull()
  })

  it('stays silent when the die size for the roll is unknown', async () => {
    renderResultCard(rolledThread({ last_rolled_die_size: null }))

    expect(screen.queryByTestId('comic-roll-result')).toBeNull()
  })

  it('never borrows a different live die for the recorded face (#7626)', async () => {
    // The rating save moves the live die (d20 -> d12) before this result clears.
    // The line is built from the result object alone, so the only die it can
    // name is the one that produced face 14.
    renderResultCard(rolledThread({ last_rolled_result: 14, last_rolled_die_size: 20 }))

    const result = await screen.findByTestId('comic-roll-result')
    expect(result).toHaveTextContent('Rolled 14 of d20')
    expect(result).not.toHaveTextContent('d12')
  })

  it('stays silent when no thread is active', async () => {
    renderResultCard(null)

    expect(screen.queryByTestId('comic-roll-result')).toBeNull()
  })
})

describe('Roll result details skeleton (#7545)', () => {
  const affinity = {
    issue_id: 77, status: 'insufficient_history', estimate: 3.5, personal_mean: null,
    model: 'fallback_equal_namespaces', single_namespace: null,
    history_rows: 0, ignored_rows: 0, matching_evidence_issues: 0,
    known_feature_count: 0, target_feature_count: 0, coverage: 0,
    matched_display_labels: [], coefficients: [], contributions: [],
    backtest: {
      status: 'insufficient_history', model: 'fallback_equal_namespaces',
      single_namespace: null, validation_mae: null, validation_rmse: null,
      test_mae: null, test_rmse: null, train_rows: 0, validation_rows: 0,
      test_rows: 0, usable_rows: 0,
    },
  }

  beforeEach(() => {
    queryClient.setDefaultOptions({ queries: { retry: false } })
  })

  afterEach(() => {
    queryClient.setDefaultOptions({})
  })

  it('shows no details skeleton for an unmapped comic', async () => {
    renderResultCard(rolledThread())
    await screen.findByTestId('comic-header-title')
    await waitFor(() => {
      expect(screen.queryByTestId('roll-result-details-skeleton')).toBeNull()
    })
  })

  it('shows no details skeleton after a failed metadata read', async () => {
    ledger = installNetworkLedger(api, {
      handlers: {
        'GET /api/v2/issues/77/comicvine': () => ({ status: 500, data: { detail: 'metadata boom' } }),
        'GET /api/v2/comicvine/issues/77/identity': () => ({ data: identity }),
        'GET /api/v2/tags/effective/issues/77': () => ({ data: noTags }),
        'GET /api/v2/issues/77/affinity': () => ({ data: affinity }),
      },
    })
    renderResultCard(rolledThread())
    await screen.findByTestId('comic-header-title')
    await waitFor(() => {
      expect(screen.queryByTestId('roll-result-details-skeleton')).toBeNull()
    })
  })

  it('shows no details skeleton after a failed tag read', async () => {
    ledger = installNetworkLedger(api, {
      handlers: {
        'GET /api/v2/issues/77/comicvine': () => ({ data: null }),
        'GET /api/v2/comicvine/issues/77/identity': () => ({ data: identity }),
        'GET /api/v2/tags/effective/issues/77': () => ({ status: 500, data: { detail: 'tags boom' } }),
        'GET /api/v2/issues/77/affinity': () => ({ data: affinity }),
      },
    })
    renderResultCard(rolledThread())
    await screen.findByTestId('comic-header-title')
    await waitFor(() => {
      expect(screen.queryByTestId('roll-result-details-skeleton')).toBeNull()
    })
  })
})

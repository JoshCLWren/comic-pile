/**
 * Roll/Candidates exact-cover repair entry point (#6203).
 *
 * A confirmed ComicVine issue whose cover is absent must offer the standalone
 * exact-ID refresh. Opening it must never enter the mapping dialog, start a
 * series/sibling preview, or trigger read/rating/queue/die changes.
 */
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import type { RatingThread } from '../pages/RollPage/types'

const INTELLIGENCE = 'GET /api/v2/issues/1668/comicvine'
const EFFECTIVE_TAGS = 'GET /api/v2/tags/effective/issues/1668'
const IDENTITY = 'GET /api/v2/comicvine/issues/1668/identity'
const REFRESH = 'POST /api/v2/comicvine/issues/1668/metadata:refresh'
const AFFINITY = 'GET /api/v2/issues/1668/affinity'
// The real client fetches a token before its first write; this is not a pillar request.
const CSRF = 'GET /api/v2/auth/csrf'
const originalAdapter = api.defaults.adapter

import { ComicPillar } from '../pages/RollPage/components/ComicPillar'

const confirmedThread: RatingThread = {
  id: 7,
  title: 'X-Men',
  issues_remaining: 5,
  queue_position: 1,
  total_issues: 180,
  reading_progress: '47.00',
  issue_id: 1668,
  issue_number: '96',
  next_issue_id: 1668,
  next_issue_number: '96',
  last_rolled_result: null,
}

describe('ComicPillar exact cover repair (#6203)', () => {
  let ledger: NetworkLedger

  /** Every request the pillar sent, as `METHOD path`. */
  function sent(): string[] {
    return ledger.requests().map((request) => `${request.method} ${request.path}`)
  }

  beforeEach(() => {
    ledger = installNetworkLedger(api, {
      handlers: {
        [CSRF]: () => ({ data: { csrf_token: 'cover-repair-csrf' } }),
        [INTELLIGENCE]: () => ({ data: null }),
        [EFFECTIVE_TAGS]: () => ({
          data: { target_type: 'Issue', target_id: 1668, direct_tags: [], effective_tags: [] },
        }),
        // Affinity panel (#7023): no rated history in these fixtures.
        [AFFINITY]: () => ({
          data: {
            issue_id: 1668, status: 'insufficient_history', estimate: 3.5, personal_mean: null,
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
        [IDENTITY]: () => ({
          data: {
            issue_id: 1668,
            thread_id: 7,
            thread_title: 'X-Men',
            has_confirmed_identity: true,
            comicvine_issue_id: '36956',
            confirmed_mappings: [],
            candidate_mappings: [],
            has_unresolved: false,
          },
        }),
        [REFRESH]: () => ({
          data: {
            issue_id: 1668,
            refreshed: true,
            comicvine_issue_id: '36956',
            outcome: 'complete',
            retry_after_seconds: null,
          },
        }),
      },
    })
  })

  afterEach(() => {
    expect(ledger.unhandled()).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  it('offers the exact-ID repair for a confirmed missing cover without mapping or reading', async () => {
    const onRefreshThread = vi.fn()

    render(
      <ComicPillar
        activeRatingThread={confirmedThread}
        coverUrl={null}
        onRefreshThread={onRefreshThread}
      />,
    )

    const repair = await screen.findByTestId('comic-mapping-refresh-cover')
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Matched')
    // The mapping dialog is not opened and no provider search starts.
    expect(
      screen.queryByPlaceholderText('Search series title or paste a ComicVine URL'),
    ).not.toBeInTheDocument()
    expect(sent().filter((request) => request.includes('/search/'))).toEqual([])

    fireEvent.click(repair)

    await waitFor(() => expect(sent()).toContain(REFRESH))
    expect(
      screen.queryByPlaceholderText('Search series title or paste a ComicVine URL'),
    ).not.toBeInTheDocument()
    expect(screen.queryByTestId('sibling-mapping-offer')).not.toBeInTheDocument()
    // The standalone repair never reads, rates, reorders the queue or changes the die.
    // The refresh is the only write it sends.
    expect(sent().filter((request) => !request.startsWith('GET '))).toEqual([REFRESH])
    expect(onRefreshThread).not.toHaveBeenCalled()
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Matched')
  })
})

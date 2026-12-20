import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import type { ReactNode } from 'react'

import { IssueAffinityPanel } from '../pages/RollPage/components/IssueAffinityPanel'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import { queryKeys } from '../query/queryKeys'
import api from '../services/api'
import type { IssueAffinityResponse } from '../services/api-issues'
import {
  installNetworkLedger,
  type LedgerHandler,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const AFFINITY_PATH = '/api/v2/issues/42/affinity'
const originalAdapter = api.defaults.adapter

let ledger: NetworkLedger
let affinityHandler: LedgerHandler

function affinityResponse(overrides: Partial<IssueAffinityResponse> = {}): IssueAffinityResponse {
  return {
    issue_id: 42,
    status: 'ready',
    estimate: 4.3636,
    personal_mean: 4.25,
    model: 'fallback_equal_namespaces',
    single_namespace: null,
    history_rows: 4,
    ignored_rows: 0,
    matching_evidence_issues: 3,
    known_feature_count: 1,
    target_feature_count: 2,
    coverage: 0.5,
    matched_display_labels: ['Writer One'],
    coefficients: [{ namespace: 'creator:writer', coefficient: 1 }],
    contributions: [
      {
        namespace: 'creator:writer',
        stable_id: '100',
        display_label: 'Writer One',
        effect: 0.1136,
        coefficient: 1,
        contribution: 0.1136,
        sample_size: 3,
        shrinkage: 8,
      },
    ],
    feature_groups: [
      {
        namespace: 'creator:writer',
        display_label: 'Creator Writer',
        sources: ['creator_credits'],
        known_features: 1,
        total_features: 1,
        coverage: 1,
      },
    ],
    backtest: {
      status: 'insufficient_history',
      model: 'fallback_equal_namespaces',
      single_namespace: null,
      validation_mae: null,
      validation_rmse: null,
      validation_half_step_mae: null,
      validation_coverage: null,
      test_mae: null,
      test_rmse: null,
      test_half_step_mae: null,
      test_coverage: null,
      train_rows: 0,
      validation_rows: 0,
      test_rows: 0,
      usable_rows: 4,
      series_grouped: {
        status: 'insufficient_history',
        model: 'fallback_equal_namespaces',
        single_namespace: null,
        validation_mae: null,
        validation_rmse: null,
        validation_half_step_mae: null,
        validation_coverage: null,
        test_mae: null,
        test_rmse: null,
        test_half_step_mae: null,
        test_coverage: null,
        train_rows: 0,
        validation_rows: 0,
        test_rows: 0,
      },
      retrospective: {
        timing: 'retrospective',
        status: 'insufficient_history',
        selected_family: 'combined',
        families: [],
      },
      as_of_rating: {
        timing: 'as_of_rating_tags_provider_metadata_retrospective',
        status: 'insufficient_history',
        selected_family: 'combined',
        families: [],
      },
      series_grouped_families: {
        timing: 'retrospective',
        status: 'insufficient_history',
        selected_family: 'combined',
        families: [],
      },
      confounding: {
        straddling_series: 0,
        straddling_rows: 0,
        held_out_rows: 0,
        held_out_rows_with_creator_and_tag_evidence: 0,
        merged_identity_features: 0,
        series_grouped_minus_chronological_test_mae: null,
      },
    },
    ...overrides,
  }
}

function affinityRequests(): number {
  return ledger.requests().filter((request) => request.path === AFFINITY_PATH).length
}

function renderPanel() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  )
  return render(<IssueAffinityPanel issueId={42} />, { wrapper })
}

describe('IssueAffinityPanel (#7023)', () => {
  beforeEach(() => {
    affinityHandler = () => ({ data: affinityResponse() })
    ledger = installNetworkLedger(api, {
      handlers: {
        'GET /api/v2/issues/43/affinity': () => new Promise(() => {}),
        [`GET ${AFFINITY_PATH}`]: (request) => affinityHandler(request),
      },
    })
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
  })

  it.each([[0.1,'0.5'], [3.24,'3.0'], [3.25,'3.5'], [3.74,'3.5'], [3.75,'4.0'],
    [4.82,'5.0'], [5.3,'5.0'], [2.980164798304940,'3.0']])(
    'automatically displays %s as %s', async (estimate, expected) => {
      affinityHandler = () => ({ data: affinityResponse({ estimate: Number(estimate) }) })
      renderPanel()
      expect(await screen.findByText(`${expected} / 5`)).toBeVisible()
      expect(screen.getByRole('status')).toHaveTextContent('3 matching rated comics · writer · your average 4.5')
      expect(affinityRequests()).toBe(1)
      expect(screen.queryByRole('button')).toBeNull()
    },
  )

  it.each([0,1,2])('uses default for %i matches', async (matches) => {
    affinityHandler = () => ({ data: affinityResponse({
      status: 'insufficient_evidence', estimate: 3.5, matching_evidence_issues: matches, contributions: [],
    }) })
    renderPanel()
    expect(await screen.findByText('3.5 / 5')).toBeVisible()
    expect(screen.getByText('Default estimate')).toBeVisible()
    expect(screen.queryByText(/rated comics|your average/)).toBeNull()
  })

  it('uses default for no history', async () => {
    affinityHandler = () => ({ data: affinityResponse({
      status: 'insufficient_history', estimate: 3.5, history_rows: 0, personal_mean: null,
      matching_evidence_issues: 0, contributions: [],
    }) })
    renderPanel()
    expect(await screen.findByText('3.5 / 5')).toBeVisible()
    expect(screen.getByText('Default estimate')).toBeVisible()
  })

  it('uses the default when a successful response declares insufficient evidence', async () => {
    affinityHandler = () => ({ data: affinityResponse({
      status: 'insufficient_evidence', estimate: 4.25, matching_evidence_issues: 0,
    }) })
    renderPanel()
    expect(await screen.findByText('3.5 / 5')).toBeVisible()
    expect(screen.getByText('Default estimate')).toBeVisible()
    expect(screen.queryByText(/your average|matching rated comics/)).not.toBeInTheDocument()
  })

  it('distinguishes a selected personal mean from matching evidence', async () => {
    affinityHandler = () => ({ data: affinityResponse({
      model: 'personal_mean', estimate: 4.25, contributions: [],
    }) })
    renderPanel()
    expect(await screen.findByText('4.5 / 5')).toBeVisible()
    expect(screen.getByText('Based on your rating average · 4 rated comics')).toBeVisible()
  })

  it('renders a tag-only unmapped issue through the exact-issue operation', async () => {
    affinityHandler = () => ({ data: affinityResponse({
      model: 'tag_mean_ridge',
      contributions: [{
        namespace: 'custom', stable_id: 'tag:moody', display_label: 'moody',
        effect: 0.5, coefficient: 1, contribution: 0.5, sample_size: 3, shrinkage: 8,
      }],
      feature_groups: [{
        namespace: 'custom', display_label: 'Custom', sources: ['tag:9'],
        known_features: 1, total_features: 1, coverage: 1,
      }],
    }) })
    renderPanel()
    expect(await screen.findByText('4.5 / 5')).toBeVisible()
    expect(screen.getByRole('status')).toHaveTextContent('3 matching rated comics · custom')
    expect(screen.queryByText(/writer/)).toBeNull()
    expect(affinityRequests()).toBe(1)
  })

  it.each(['tag', 'future'])('uses the contributing namespace: %s', async (namespace) => {
    affinityHandler = () => ({ data: affinityResponse({
      contributions: [{ ...affinityResponse().contributions[0], namespace }],
    }) })
    renderPanel()
    expect(await screen.findByText(/3 matching rated comics/)).toHaveTextContent(namespace)
    expect(screen.queryByText(/writer/)).toBeNull()
  })

  it('automatically displays the prediction for an owned issue resolved to its canonical copy', async () => {
    affinityHandler = () => ({ data: affinityResponse({ issue_id: 17, estimate: 4.25 }) })
    const view = renderPanel()
    expect(await screen.findByText('4.5 / 5')).toBeVisible()
    expect(screen.getByRole('status')).toHaveTextContent('3 matching rated comics')
    expect(ledger.requests().filter((r) => r.path.endsWith('/affinity')).map((r) => r.path)).toEqual([AFFINITY_PATH])
    expect(screen.queryByText('Unavailable')).not.toBeInTheDocument()
    expect(screen.queryByText('Default estimate')).not.toBeInTheDocument()

    view.rerender(<IssueAffinityPanel issueId={43} />)
    expect(screen.getByRole('status')).toHaveTextContent('Loading…')
    expect(screen.queryByText('4.5 / 5')).not.toBeInTheDocument()
    await waitFor(() => expect(ledger.requests().filter((r) => r.path.endsWith('/affinity')).map((r) => r.path)).toEqual([
      AFFINITY_PATH, '/api/v2/issues/43/affinity',
    ]))
  })

  it('never renders the previous selection while the next issue loads', async () => {
    const view = renderPanel()
    expect(await screen.findByText('4.5 / 5')).toBeVisible()
    view.rerender(<IssueAffinityPanel issueId={43} />)
    expect(screen.getByRole('status')).toHaveTextContent('Loading…')
    expect(screen.queryByText(/\/ 5/)).toBeNull()
    await waitFor(() => expect(ledger.requests().filter(r => r.path.endsWith('/43/affinity'))).toHaveLength(1))
  })

  it('ignores a late result for a different reader on the same selected issue', async () => {
    const client = new QueryClient()
    const panel = (id: number) => (
      <QueryClientProvider client={client}>
        {/* SAFETY: the prediction hook reads only the signed-in reader id. */}
        <AuthContext.Provider value={cast<AuthContextValue>({ user: { id } })}>
          <IssueAffinityPanel issueId={42} />
        </AuthContext.Provider>
      </QueryClientProvider>
    )
    let release!: () => void
    const pending = new Promise<void>(resolve => { release = resolve })
    affinityHandler = async () => {
      await pending
      return { data: affinityResponse() }
    }
    const view = render(panel(1))
    await waitFor(() => expect(affinityRequests()).toBe(1))
    affinityHandler = () => ({ data: affinityResponse({ estimate: 2.25 }) })
    view.rerender(panel(2))
    expect(await screen.findByText('2.5 / 5')).toBeVisible()
    release()
    await waitFor(() => expect(client.getQueryData(queryKeys.affinity.detail(42, 1))).toBeDefined())
    expect(screen.getByText('2.5 / 5')).toBeVisible()
    expect(screen.queryByText('4.5 / 5')).toBeNull()
    expect(affinityRequests()).toBe(2)
  })

  it.each([422,503])('never fakes an estimate on %i', async (status) => {
    affinityHandler = () => ({ status, data: { detail: 'unavailable' } })
    renderPanel()
    expect(await screen.findByText(/Unavailable/)).toBeVisible()
    expect(screen.queryByText(/\/ 5/)).toBeNull()
    expect(screen.queryByRole('button')).toBeNull()
  })
})

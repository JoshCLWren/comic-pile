import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import type { ReactNode } from 'react'

import { IssueAffinityPanel } from '../pages/RollPage/components/IssueAffinityPanel'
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
      },
    ],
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
      usable_rows: 4,
    },
    ...overrides,
  }
}

function affinityRequests(): number {
  return ledger.requests().filter((request) => request.path === AFFINITY_PATH).length
}

async function expandPanel() {
  await userEvent.click(screen.getByRole('button', { name: 'Show estimate' }))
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
        [`GET ${AFFINITY_PATH}`]: (request) => affinityHandler(request),
      },
    })
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
  })

  it('renders the estimate, signed contribution, and partial-coverage evidence', async () => {
    renderPanel()
    expect(affinityRequests()).toBe(0)
    await expandPanel()

    expect(await screen.findByText('4.4')).toBeTruthy()
    expect(screen.getByText(/your average/)).toBeTruthy()
    expect(screen.getByText('Writer One · writer')).toBeTruthy()
    expect(screen.getByText('+0.11')).toBeTruthy()
    expect(screen.getByText('Based on 3 rated comics · 1 of 2 credits matched')).toBeTruthy()
    expect(screen.getByText('Estimate only — not your rating.')).toBeTruthy()
    expect(affinityRequests()).toBe(1)
  })

  it('shows loading state while the estimate is pending', async () => {
    affinityHandler = () => new Promise(() => {})

    renderPanel()
    await expandPanel()

    expect(screen.getByRole('status').textContent).toContain('Loading your estimate')
  })

  it('shows the insufficient-history copy for a typed null estimate', async () => {
    affinityHandler = () => ({
      data: affinityResponse({
        status: 'insufficient_history',
        estimate: null,
        personal_mean: null,
        matching_evidence_issues: 0,
        known_feature_count: 0,
        target_feature_count: 1,
        coverage: 0,
        contributions: [],
      }),
    })

    renderPanel()
    await expandPanel()

    expect(await screen.findByText('Not enough rated comics yet for an estimate.')).toBeTruthy()
  })

  it('shows the insufficient-evidence copy with evidence counts', async () => {
    affinityHandler = () => ({
      data: affinityResponse({
        status: 'insufficient_evidence',
        estimate: null,
        matching_evidence_issues: 2,
        contributions: [],
      }),
    })

    renderPanel()
    await expandPanel()

    expect(
      await screen.findByText('Not enough matching rated comics for this issue yet.'),
    ).toBeTruthy()
    expect(screen.getByText('Based on 2 rated comics · 1 of 2 credits matched')).toBeTruthy()
  })

  it('retries a generic load failure', async () => {
    affinityHandler = () => ({ status: 503, data: { detail: 'unavailable' } })

    renderPanel()
    await expandPanel()

    expect(await screen.findByText('Could not load your estimate.')).toBeTruthy()
    const before = affinityRequests()
    await userEvent.click(screen.getByRole('button', { name: 'Retry estimate' }))
    await waitFor(() => expect(affinityRequests()).toBeGreaterThan(before))
  })

  it('surfaces the over-bounds 422 message without a retry', async () => {
    affinityHandler = () => ({
      status: 422,
      data: { detail: 'affinity history exceeds supported bounds' },
    })

    renderPanel()
    await expandPanel()

    expect(
      await screen.findByText('Your rated history is too large for an estimate right now.'),
    ).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Retry estimate' })).toBeNull()
  })
})

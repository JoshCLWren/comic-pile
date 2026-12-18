import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { QueryClientProvider } from '@tanstack/react-query'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ComponentProps } from 'react'
import type {
  SeriesMappingCommitRequest,
  SeriesMappingCommitResponse,
  SeriesMappingPreviewResponse,
  SeriesMappingPreviewRow,
} from '../services/api-series-mapping'
import api from '../services/api'
import { queryClient } from '../query/queryClient'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import SiblingSeriesMappingOffer from '../components/SiblingSeriesMappingOffer'

const PREVIEW = 'POST /api/v2/seriesMappings:preview'
const COMMIT = 'POST /api/v2/series-mapping-commits'
/** The confirmed issues' cards are re-read once the commit lands. */
const CARDS = 'POST /api/v2/issues/cards'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let previewAnswer: SeriesMappingPreviewResponse
let commitBodies: SeriesMappingCommitRequest[]

function previewRow(overrides: Partial<SeriesMappingPreviewRow>): SeriesMappingPreviewRow {
  return {
    row_id: 'issue:2',
    issue_id: 2,
    issue_number: '2',
    title: 'Saga #2',
    classification: 'safe_exact_match',
    thread_id: 10,
    thread_title: 'Saga',
    current_mapping_status: null,
    proposed_mapping: true,
    default_selected: true,
    metadata_refresh_required: false,
    reason: null,
    ...overrides,
  }
}

const ORIGIN_ROW = previewRow({
  row_id: 'issue:1',
  issue_id: 1,
  issue_number: '1',
  title: 'Saga #1',
  classification: 'already_confirmed',
  proposed_mapping: false,
  default_selected: false,
})

const SIBLING_ROW = previewRow({})

function previewResponse(
  rows: SeriesMappingPreviewRow[],
  overrides: Partial<SeriesMappingPreviewResponse> = {},
): SeriesMappingPreviewResponse {
  return {
    preview_token: 'tok',
    scope: {
      status: 'available',
      scope_key: 'k',
      origin_issue_id: 1,
      series_label: 'Saga',
      basis: 'b',
    },
    provider_series: null,
    counts: {
      already_confirmed: 0,
      safe_exact_match: 0,
      needs_review_ambiguous: 0,
      needs_review_conflict: 0,
      unresolved: 0,
      excluded_special: 0,
    },
    rows,
    issued_at: 1,
    expires_at: null,
    ...overrides,
  }
}

const COMMIT_SUCCESS: SeriesMappingCommitResponse = {
  idempotency_key: 'sibling-mapping-1-1',
  confirmed_issue_ids: [2],
  already_confirmed_issue_ids: [],
  needs_review_issue_ids: [],
  hydration_queued_issue_ids: [],
  series_mapping: {
    provider: 'comicvine',
    external_id: '20764',
    status: 'confirmed',
    evidence_source: 'user_confirmed',
  },
}

function renderOffer(overrides: Partial<ComponentProps<typeof SiblingSeriesMappingOffer>> = {}) {
  render(
    <QueryClientProvider client={queryClient}>
      <SiblingSeriesMappingOffer
        originIssueId={1}
        provider="comicvine"
        providerSeriesExternalId="20764"
        seriesLabel="Saga (2012)"
        onMapped={vi.fn()}
        onDismiss={vi.fn()}
        {...overrides}
      />
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  queryClient.clear()
  previewAnswer = previewResponse([ORIGIN_ROW, SIBLING_ROW])
  commitBodies = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [PREVIEW]: () => ({ data: previewAnswer }),
      [COMMIT]: () => ({ data: COMMIT_SUCCESS }),
      [CARDS]: () => ({ data: { items: [] } }),
    },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = config => {
    if (config.method === 'post' && config.url?.endsWith('/v2/series-mapping-commits')) {
      // SAFETY: the commit service serializes a SeriesMappingCommitRequest as this body.
      commitBodies.push(JSON.parse(String(config.data)) as SeriesMappingCommitRequest)
    }
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
  queryClient.clear()
})

describe('SiblingSeriesMappingOffer explicit selection', () => {
  it('checks an exact-match row the preview did not pre-select and approves only it', async () => {
    // A preview may ship an exact match unselected. The reader must still be
    // able to opt it in instead of facing a permanently disabled approval
    // (#6563).
    previewAnswer = previewResponse([
      ORIGIN_ROW,
      previewRow({
        row_id: 'issue:3',
        issue_id: 3,
        issue_number: '3',
        default_selected: false,
      }),
    ])

    renderOffer()

    const checkbox = await screen.findByRole('checkbox', { name: /#3/ })
    expect(checkbox).not.toBeChecked()
    expect(screen.getByTestId('sibling-mapping-approve')).toBeDisabled()

    fireEvent.click(checkbox)

    expect(checkbox).toBeChecked()
    expect(screen.getByTestId('sibling-mapping-approve')).toHaveTextContent('Map 1 issue')
    fireEvent.click(screen.getByTestId('sibling-mapping-approve'))

    await waitFor(() => expect(commitBodies).toHaveLength(1))
    expect(commitBodies[0].approved_row_ids).toEqual(['issue:3'])
  })
})

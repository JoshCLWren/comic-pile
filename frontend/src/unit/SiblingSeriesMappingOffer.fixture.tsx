import { render } from '@testing-library/react'
import { vi } from 'vitest'
import type { ComponentProps } from 'react'
import type {
  SeriesMappingCommitResponse,
  SeriesMappingPreviewResponse,
  SeriesMappingPreviewRow,
} from '../services/api-series-mapping'

const { useSiblingSeriesMappingPreviewMock, useCommitSeriesMappingMock } = vi.hoisted(() => ({
  useSiblingSeriesMappingPreviewMock: vi.fn(),
  useCommitSeriesMappingMock: vi.fn(),
}))

vi.mock('../hooks/useSiblingSeriesMapping', () => ({
  useSiblingSeriesMappingPreview: useSiblingSeriesMappingPreviewMock,
  useCommitSeriesMapping: useCommitSeriesMappingMock,
}))

import SiblingSeriesMappingOffer from '../components/SiblingSeriesMappingOffer'

export function previewRow(overrides: Partial<SeriesMappingPreviewRow>): SeriesMappingPreviewRow {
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
    reason: null,
    ...overrides,
  }
}

export const ORIGIN_ROW = previewRow({
  row_id: 'issue:1',
  issue_id: 1,
  issue_number: '1',
  title: 'Saga #1',
  classification: 'already_confirmed',
  proposed_mapping: false,
  default_selected: false,
})

export const SIBLING_ROW = previewRow({})

export function previewResponse(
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

export const COMMIT_SUCCESS: SeriesMappingCommitResponse = {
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

export function mockPreview(data: SeriesMappingPreviewResponse | undefined, overrides = {}) {
  useSiblingSeriesMappingPreviewMock.mockReturnValue({
    data,
    isPending: false,
    isError: false,
    refetch: vi.fn(),
    reset: vi.fn(),
    ...overrides,
  })
}

export function mockCommit(overrides = {}) {
  useCommitSeriesMappingMock.mockReturnValue({
    mutate: vi.fn(),
    isPending: false,
    isError: false,
    isSuccess: false,
    data: null,
    error: null,
    reset: vi.fn(),
    ...overrides,
  })
}

export function renderOffer(
  overrides: Partial<ComponentProps<typeof SiblingSeriesMappingOffer>> = {},
) {
  render(
    <SiblingSeriesMappingOffer
      originIssueId={1}
      provider="comicvine"
      providerSeriesExternalId="20764"
      seriesLabel="Saga (2012)"
      onMapped={vi.fn()}
      onDismiss={vi.fn()}
      {...overrides}
    />,
  )
}

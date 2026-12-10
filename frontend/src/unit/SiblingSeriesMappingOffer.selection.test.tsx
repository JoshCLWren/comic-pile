import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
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

function mockPreview(data: SeriesMappingPreviewResponse | undefined, overrides = {}) {
  useSiblingSeriesMappingPreviewMock.mockReturnValue({
    data,
    isPending: false,
    isError: false,
    refetch: vi.fn(),
    reset: vi.fn(),
    ...overrides,
  })
}

function mockCommit(overrides = {}) {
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

function renderOffer(overrides: Partial<ComponentProps<typeof SiblingSeriesMappingOffer>> = {}) {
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

beforeEach(() => {
  vi.clearAllMocks()
  mockPreview(previewResponse([ORIGIN_ROW, SIBLING_ROW]))
  mockCommit()
})

describe('SiblingSeriesMappingOffer explicit selection', () => {
  it('checks an exact-match row the preview did not pre-select and approves only it', () => {
    // A preview may ship an exact match unselected. The reader must still be
    // able to opt it in instead of facing a permanently disabled approval
    // (#6563).
    mockPreview(
      previewResponse([
        ORIGIN_ROW,
        previewRow({
          row_id: 'issue:3',
          issue_id: 3,
          issue_number: '3',
          default_selected: false,
        }),
      ]),
    )
    const mutate = vi.fn()
    mockCommit({ mutate })

    renderOffer()

    const checkbox = screen.getByRole('checkbox', { name: /#3/ })
    expect(checkbox).not.toBeChecked()
    expect(screen.getByTestId('sibling-mapping-approve')).toBeDisabled()

    fireEvent.click(checkbox)

    expect(checkbox).toBeChecked()
    expect(screen.getByTestId('sibling-mapping-approve')).toHaveTextContent('Map 1 issue')
    fireEvent.click(screen.getByTestId('sibling-mapping-approve'))

    expect(mutate.mock.calls[0][0].approved_row_ids).toEqual(['issue:3'])
  })
})

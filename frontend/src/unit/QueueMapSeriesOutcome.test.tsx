import { render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import QueueMapSeriesOutcome from '../components/QueueMapSeriesOutcome'
import type { SeriesMappingCommitResponse } from '../services/api-series-mapping'

function commitResult(
  overrides: Partial<SeriesMappingCommitResponse> = {},
): SeriesMappingCommitResponse {
  return {
    idempotency_key: 'key',
    confirmed_issue_ids: [2],
    already_confirmed_issue_ids: [],
    needs_review_issue_ids: [],
    hydration_queued_issue_ids: [],
    series_mapping: {
      provider: 'comicvine',
      external_id: '20764',
      status: 'confirmed',
      evidence_source: 'user_series_confirmation',
    },
    ...overrides,
  }
}

describe('QueueMapSeriesOutcome', () => {
  it('reports saved, unchanged, unresolved and conflict outcomes for a partial commit', () => {
    render(
      <QueueMapSeriesOutcome
        result={commitResult({
          confirmed_issue_ids: [2, 3],
          already_confirmed_issue_ids: [4],
          needs_review_issue_ids: [5],
          refused_rows: [
            {
              row_id: 'issue:6',
              issue_id: 6,
              thread_id: 7,
              reason_code: 'row_identity_changed',
              correlation_id: 'correlation-6',
            },
          ],
          cover_outcomes: [
            { row_id: 'issue:2', issue_id: 2, thread_id: 7, status: 'saved' },
            {
              row_id: 'issue:3',
              issue_id: 3,
              thread_id: 7,
              status: 'unresolved',
              reason_code: 'provider_has_no_artwork',
            },
          ],
        })}
        seriesName="Saga"
        includesMetadataRefresh={false}
      />,
    )

    const outcome = screen.getByTestId('queue-map-series-outcome')
    expect(outcome).toHaveTextContent('2 issues matched to Saga')
    expect(outcome).toHaveTextContent('1 already linked and left unchanged')
    expect(outcome).toHaveTextContent('1 unresolved and left for review')
    expect(outcome).toHaveTextContent('1 saved without a cover (ComicVine has no usable cover)')
    expect(outcome).toHaveTextContent(
      '1 not applied (the ComicVine match changed after preview)',
    )
    expect(outcome).not.toHaveTextContent('Nothing was changed')
  })

  it('does not count an already-confirmed row as both saved and unchanged', () => {
    render(
      <QueueMapSeriesOutcome
        result={commitResult({
          // Issue 3 is applied by this commit but was already confirmed, so it
          // belongs to the unchanged group only.
          confirmed_issue_ids: [2, 3],
          already_confirmed_issue_ids: [3],
          cover_outcomes: [
            { row_id: 'issue:2', issue_id: 2, thread_id: 7, status: 'saved' },
            { row_id: 'issue:3', issue_id: 3, thread_id: 7, status: 'unchanged' },
          ],
        })}
        seriesName="Saga"
        includesMetadataRefresh={false}
      />,
    )

    const outcome = screen.getByTestId('queue-map-series-outcome')
    expect(outcome).toHaveTextContent('1 issue matched to Saga')
    expect(outcome).toHaveTextContent('1 already linked and left unchanged')
    expect(outcome).not.toHaveTextContent('2 issues matched')
  })

  it('separates a conflicting confirmed mapping from other refusals', () => {
    render(
      <QueueMapSeriesOutcome
        result={commitResult({
          confirmed_issue_ids: [2],
          needs_review_issue_ids: [5],
          refused_rows: [
            {
              row_id: 'issue:6',
              issue_id: 6,
              thread_id: 7,
              reason_code: 'confirmed_mapping_conflict',
              correlation_id: 'correlation-6',
            },
            {
              row_id: 'issue:7',
              issue_id: 7,
              thread_id: 7,
              reason_code: 'row_identity_changed',
              correlation_id: 'correlation-7',
            },
          ],
        })}
        seriesName="Saga"
        includesMetadataRefresh={false}
      />,
    )

    const outcome = screen.getByTestId('queue-map-series-outcome')
    expect(outcome).toHaveTextContent('1 issue matched to Saga')
    expect(outcome).toHaveTextContent('1 unresolved and left for review')
    expect(outcome).toHaveTextContent(
      '1 blocked by a conflicting confirmed ComicVine match',
    )
    expect(outcome).toHaveTextContent(
      '1 not applied (the ComicVine match changed after preview)',
    )
    expect(outcome).not.toHaveTextContent('Nothing was changed')
  })

  it('falls back to a safe reason for an unknown row code', () => {
    render(
      <QueueMapSeriesOutcome
        result={commitResult({
          refused_rows: [
            {
              row_id: 'issue:9',
              issue_id: 9,
              thread_id: 7,
              reason_code: 'future_reason',
              correlation_id: 'correlation-9',
            },
          ],
        })}
        seriesName="Saga"
        includesMetadataRefresh={false}
      />,
    )

    expect(screen.getByTestId('queue-map-series-outcome')).toHaveTextContent(
      '1 not applied (the row could not be applied)',
    )
  })
})

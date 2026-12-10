import { describe, expect, it } from 'vitest'
import {
  bulkApprovableSeriesMappingRows,
  createSeriesMappingApi,
  isOwnedSeriesMappingRow,
  selectedSeriesMappingRowIds,
  seriesMappingScopeMessage,
  SERIES_MAPPING_NEXT_STEPS,
  toggleSeriesMappingRowSelection,
  type SeriesMappingPreviewRow,
} from '../services/api-series-mapping'
import { createHttpClientStub } from './httpClientStub'

const previewRequest = {
  origin_issue_id: 42,
  provider: 'comicvine',
  provider_series_external_id: '4050-1',
}

describe('seriesMappingApi.preview', () => {
  it('posts the stateless preview to the canonical v2 custom method (#5716)', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({
      preview_token: 'signed-token',
      scope: { status: 'available', scope_key: 'exact:42:1', origin_issue_id: 42, series_label: null, basis: null },
      provider_series: null,
      counts: {
        already_confirmed: 0,
        safe_exact_match: 1,
        needs_review_ambiguous: 0,
        needs_review_conflict: 0,
        unresolved: 1,
        excluded_special: 0,
      },
      rows: [],
      issued_at: 1,
      expires_at: 601,
    })

    const api = createSeriesMappingApi(client)
    const result = await api.preview(previewRequest)

    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/seriesMappings:preview', previewRequest)
    expect(result.preview_token).toBe('signed-token')
  })

  it('sends the scope mode untouched so queue and sibling previews keep their semantics', async () => {
    const client = createHttpClientStub()
    const request = { ...previewRequest, scope_mode: 'queue_thread_bootstrap' as const }
    client.post.mockResolvedValueOnce({ rows: [] })

    await createSeriesMappingApi(client).preview(request)

    expect(client.post).toHaveBeenCalledWith('/v2/seriesMappings:preview', request)
  })
})

describe('seriesMappingApi.commit', () => {
  it('keeps the durable v2 commit as the only writing operation (#5716)', async () => {
    const client = createHttpClientStub()
    const request = {
      preview_token: 'signed-token',
      idempotency_key: 'key-1',
      approved_row_ids: ['issue:42'],
    }
    client.post.mockResolvedValueOnce({ confirmed_issue_ids: [42] })

    const api = createSeriesMappingApi(client)
    await api.commit(request)

    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/series-mapping-commits', request)
  })
})

describe('owned row approval boundary', () => {
  const row = (overrides: Partial<SeriesMappingPreviewRow> = {}): SeriesMappingPreviewRow => ({
    row_id: 'issue:42',
    issue_id: 42,
    issue_number: '1',
    title: null,
    classification: 'safe_exact_match',
    thread_id: 7,
    thread_title: 'Series',
    current_mapping_status: null,
    proposed_mapping: true,
    default_selected: true,
    metadata_refresh_required: false,
    reason: null,
    ...overrides,
  })

  it('rejects provider-only rows from the bulk approval set', () => {
    const providerOnly = row({
      row_id: 'roster:99',
      issue_id: 99,
      classification: 'unresolved',
      thread_id: null,
      default_selected: false,
      proposed_mapping: false,
    })

    expect(isOwnedSeriesMappingRow(providerOnly)).toBe(false)
    expect(bulkApprovableSeriesMappingRows([providerOnly])).toEqual([])
    expect(bulkApprovableSeriesMappingRows([row(), providerOnly])).toEqual([row()])
  })
})

describe('explicit row selection', () => {
  const row = (overrides: Partial<SeriesMappingPreviewRow> = {}): SeriesMappingPreviewRow => ({
    row_id: 'issue:42',
    issue_id: 42,
    issue_number: '1',
    title: null,
    classification: 'safe_exact_match',
    thread_id: 7,
    thread_title: 'Series',
    current_mapping_status: null,
    proposed_mapping: true,
    default_selected: true,
    metadata_refresh_required: false,
    reason: null,
    ...overrides,
  })

  it('approves the rows the preview pre-selected when the reader changed nothing', () => {
    const rows = [row(), row({ row_id: 'issue:43', issue_id: 43, issue_number: '2' })]

    expect(selectedSeriesMappingRowIds(rows, new Map())).toEqual(['issue:42', 'issue:43'])
  })

  it('approves a row the preview left unselected once the reader checks it (#6563)', () => {
    // A mismatched volume ships exact-match rows unselected (#6546). Recording
    // that check as a selection override is what makes them committable.
    const rows = [
      row({ row_id: 'issue:1', issue_id: 1, default_selected: false }),
      row({ row_id: 'issue:2', issue_id: 2, default_selected: false }),
    ]

    const selection = toggleSeriesMappingRowSelection(new Map(), 'issue:2', true)

    expect(selectedSeriesMappingRowIds(rows, selection)).toEqual(['issue:2'])
  })

  it('drops a pre-selected row the reader clears and restores it on re-check', () => {
    const rows = [row(), row({ row_id: 'issue:43', issue_id: 43, issue_number: '2' })]

    const cleared = toggleSeriesMappingRowSelection(new Map(), 'issue:42', false)
    expect(selectedSeriesMappingRowIds(rows, cleared)).toEqual(['issue:43'])

    const restored = toggleSeriesMappingRowSelection(cleared, 'issue:42', true)
    expect(selectedSeriesMappingRowIds(rows, restored)).toEqual(['issue:42', 'issue:43'])
  })

  it('keeps the preview order and ignores a decision for a row that no longer exists', () => {
    const rows = [
      row({ row_id: 'issue:9', issue_id: 9, issue_number: '9', default_selected: false }),
      row({ row_id: 'issue:1', issue_id: 1, issue_number: '1', default_selected: false }),
    ]

    const selection = new Map([
      ['issue:1', true],
      ['issue:gone', true],
    ])

    expect(selectedSeriesMappingRowIds(rows, selection)).toEqual(['issue:1'])
  })

  it('never mutates the selection it was given', () => {
    const previous = new Map([['issue:1', false]])

    toggleSeriesMappingRowSelection(previous, 'issue:1', true)

    expect(previous.get('issue:1')).toBe(false)
  })
})

describe('seriesMappingScopeMessage', () => {
  it('gives actionable next steps for non-match scope outcomes', () => {
    const message = seriesMappingScopeMessage('queue_thread_bootstrap_no_exact_match')
    expect(message).toContain('No issue numbers in this series match this ComicVine volume safely')
    expect(message).toContain('Search by a different name')
    expect(message).toContain('paste a ComicVine volume or issue URL')
    expect(message).toContain('map the issue manually')
  })

  it('keeps outage guidance distinct from mismatch guidance', () => {
    const outage = seriesMappingScopeMessage('provider_roster_unavailable')
    expect(outage).toContain('Try again')
    expect(outage).not.toContain(SERIES_MAPPING_NEXT_STEPS)
  })
})

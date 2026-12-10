import { beforeEach, describe, expect, it } from 'vitest'

import { createCblSourcesApi } from '../services/api-cbl-sources'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const cblSourcesApi = createCblSourcesApi(client)

const nativeComparisonMatch = {
  list_id: 7,
  list_name: 'Ultimate Reading Order',
  source_path: 'Marvel/Ultimate.cbl',
  source_repository: 'JoshCLWren/CBL-ReadingLists',
  source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel/Ultimate.cbl',
  revision_sha: 'abcdef1234567890',
  declared_issue_count: 3,
  entries_total: 3,
  distinct_source_issues: 3,
  matched_input_count: 1,
  input_total: 1,
  matched_occurrence_count: 1,
  duplicate_match_count: 0,
  source_only_issue_count: 2,
  input_coverage_percentage: 100,
  source_coverage_percentage: 33,
  order_status: 'same_order',
  order_pair_count: 1,
  order_disagreement_count: 0,
  matched_input_ids: ['4000-1'],
  missing_input_ids: [],
  score: 70,
}

describe('cblSourcesApi compare (#6501)', () => {
  beforeEach(() => {
    client.post.mockReset()
  })

  it('posts the comicvine ids to the v2 compare endpoint and maps the response', async () => {
    client.post.mockResolvedValue({
      comicvine_issue_ids: ['4000-1'],
      input_total: 1,
      candidates_total: 1,
      candidates: [{ ...nativeComparisonMatch, order_status: 'reordered' }],
    })

    const result = await cblSourcesApi.compare(['4000-1'], 25)

    expect(client.post).toHaveBeenCalledTimes(1)
    // SAFETY: compare makes exactly one POST whose body is the request payload.
    const [path, body, config] = client.post.mock.calls[0] as [
      string,
      { comicvine_issue_ids: string[] },
      { params: Record<string, string> },
    ]
    expect(path).toBe('/v2/cblSources:compare')
    expect(body).toEqual({ comicvine_issue_ids: ['4000-1'] })
    expect(config).toEqual({ params: { limit: '25' } })
    expect(result).toEqual({
      comicvine_issue_ids: ['4000-1'],
      input_total: 1,
      candidates_total: 1,
      candidates: [expect.objectContaining({ order_status: 'reordered', declared_issue_count: 3 })],
    })
  })

  it('coerces unknown order statuses to not_comparable and null declared counts', async () => {
    client.post.mockResolvedValue({
      comicvine_issue_ids: [],
      input_total: 0,
      candidates_total: 1,
      candidates: [{ ...nativeComparisonMatch, declared_issue_count: null, order_status: 'ambiguous' }],
    })

    const result = await cblSourcesApi.compare(['4000-1'])

    expect(result.candidates).toHaveLength(1)
    expect(result.candidates[0].order_status).toBe('not_comparable')
    expect(result.candidates[0].declared_issue_count).toBeNull()
  })
})

describe('cblSourcesApi readingListCandidates (#6501)', () => {
  beforeEach(() => {
    client.get.mockReset()
  })

  it('gets the v2 cblCandidates endpoint and maps the paginated page to the UI types', async () => {
    client.get.mockResolvedValue({
      list_id: 42,
      list_name: 'My Reading List',
      input_entry_count: 2,
      input_confirmed_total: 1,
      input_missing_count: 1,
      input_conflict_count: 0,
      input_ids: ['4000-1', '4000-2'],
      entries: [
        {
          position: 1,
          issue_id: 11,
          series_name: 'Ultimate Spider-Man',
          issue_number: '1',
          comicvine_issue_id: '4000-1',
          comicvine_issue_ids: ['4000-1'],
          identity_status: 'confirmed',
        },
        {
          position: 2,
          issue_id: 12,
          series_name: 'Ultimate Spider-Man',
          issue_number: '2',
          comicvine_issue_id: null,
          comicvine_issue_ids: ['4000-2'],
          identity_status: 'mystery_status',
        },
      ],
      candidates: [nativeComparisonMatch],
      page: 1,
      page_size: 50,
      total: 1,
      total_pages: 1,
      has_next: false,
      has_previous: false,
      next_page_token: null,
      previous_page_token: null,
    })

    const result = await cblSourcesApi.readingListCandidates(42, 25)

    expect(client.get).toHaveBeenCalledTimes(1)
    // SAFETY: readingListCandidates makes exactly one GET.
    const [path, config] = client.get.mock.calls[0] as [
      string,
      { params: Record<string, string> },
    ]
    expect(path).toBe('/v2/reading-lists/42/cblCandidates')
    expect(config).toEqual({ params: { page_size: '25' } })
    expect(result).toMatchObject({
      list_id: 42,
      list_name: 'My Reading List',
      input_entry_count: 2,
      input_confirmed_total: 1,
      input_missing_count: 1,
      input_conflict_count: 0,
      input_ids: ['4000-1', '4000-2'],
      candidates_total: 1,
    })
    // pagination fields are dropped by the existing UI contract
    expect(result).not.toHaveProperty('page')
    expect(result).not.toHaveProperty('page_size')
    expect(result).not.toHaveProperty('total')
    expect(result).not.toHaveProperty('has_next')
    expect(result).not.toHaveProperty('has_previous')
    expect(result).not.toHaveProperty('total_pages')
    expect(result).not.toHaveProperty('next_page_token')
    expect(result).not.toHaveProperty('previous_page_token')
    expect(result.candidates[0]).toEqual(
      expect.objectContaining({ order_status: 'same_order', declared_issue_count: 3 }),
    )
    expect(result.entries[0].identity_status).toBe('confirmed')
    expect(result.entries[0].comicvine_issue_id).toBe('4000-1')
    // unknown identity statuses and null ids normalize onto the UI contract
    expect(result.entries[1].identity_status).toBe('missing')
    expect(result.entries[1].comicvine_issue_id).toBeNull()
    expect(result.entries[1].comicvine_issue_ids).toEqual(['4000-2'])
  })
})

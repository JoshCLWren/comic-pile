import { beforeEach, describe, expect, it } from 'vitest'

import { createCblSourcesApi } from '../services/api-cbl-sources'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const cblSourcesApi = createCblSourcesApi(client)

const comparisonMatchFixture = {
  list_id: 7,
  list_name: 'Shared CBL',
  source_path: 'shared/shared.cbl',
  source_repository: 'example/cbls',
  source_ref: 'main',
  revision_sha: 'deadbee',
  declared_issue_count: null,
  entries_total: 12,
  distinct_source_issues: 10,
  matched_input_count: 2,
  input_total: 2,
  matched_occurrence_count: 2,
  duplicate_match_count: 0,
  source_only_issue_count: 8,
  input_coverage_percentage: 100,
  source_coverage_percentage: 20,
  order_status: 'same_order',
  order_pair_count: 1,
  order_disagreement_count: 0,
  matched_input_ids: ['4000-1', '4000-2'],
  missing_input_ids: [] as string[],
  score: 88,
}

describe('cblSourcesApi.compare (v2)', () => {
  beforeEach(() => {
    client.post.mockReset()
  })

  it('posts the comicvine ids to the v2 compare endpoint and maps the response', async () => {
    client.post.mockResolvedValue({
      comicvine_issue_ids: ['4000-1', '4000-2'],
      input_total: 2,
      candidates_total: 1,
      candidates: [comparisonMatchFixture],
    })

    const result = await cblSourcesApi.compare(['4000-1', '4000-2'], 25)

    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith(
      '/v2/cblSources:compare',
      { comicvine_issue_ids: ['4000-1', '4000-2'] },
      { params: { limit: '25' } },
    )
    expect(String(client.post.mock.calls[0][0])).not.toContain('/v1/')
    expect(result).toEqual({
      comicvine_issue_ids: ['4000-1', '4000-2'],
      input_total: 2,
      candidates_total: 1,
      candidates: [{ ...comparisonMatchFixture, declared_issue_count: null, order_status: 'same_order' }],
    })
  })

  it('defaults the limit to 50', async () => {
    client.post.mockResolvedValue({
      comicvine_issue_ids: ['4000-9'],
      input_total: 1,
      candidates_total: 0,
      candidates: [],
    })

    await cblSourcesApi.compare(['4000-9'])

    expect(client.post).toHaveBeenCalledWith(
      '/v2/cblSources:compare',
      { comicvine_issue_ids: ['4000-9'] },
      { params: { limit: '50' } },
    )
  })

  it('coerces unknown order_status values to not_comparable and keeps a numeric declared count', async () => {
    client.post.mockResolvedValue({
      comicvine_issue_ids: ['4000-1'],
      input_total: 1,
      candidates_total: 1,
      candidates: [{ ...comparisonMatchFixture, order_status: 'sideways', declared_issue_count: 7 }],
    })

    const result = await cblSourcesApi.compare(['4000-1'])

    expect(result.candidates[0].order_status).toBe('not_comparable')
    expect(result.candidates[0].declared_issue_count).toBe(7)
  })
})

describe('cblSourcesApi.readingListCandidates (v2)', () => {
  beforeEach(() => {
    client.get.mockReset()
  })

  const candidatesPage = {
    list_id: 42,
    list_name: 'My List',
    input_entry_count: 2,
    input_confirmed_total: 1,
    input_missing_count: 1,
    input_conflict_count: 0,
    input_ids: ['4000-1'],
    entries: [
      {
        position: 1,
        issue_id: 101,
        series_name: 'B.P.R.D.',
        issue_number: '1',
        comicvine_issue_id: '4000-1',
        comicvine_issue_ids: ['4000-1'],
        identity_status: 'confirmed',
      },
      {
        position: 2,
        issue_id: 102,
        series_name: 'B.P.R.D.',
        issue_number: '2',
        comicvine_issue_id: null,
        comicvine_issue_ids: [] as string[],
        identity_status: 'missing',
      },
    ],
    candidates: [comparisonMatchFixture],
    page: 1,
    page_size: 50,
    total: 1,
    total_pages: 1,
    has_next: false,
    has_previous: false,
  }

  it('fetches the v2 candidates collection and maps the page into the UI candidate shape', async () => {
    client.get.mockResolvedValue(candidatesPage)

    const result = await cblSourcesApi.readingListCandidates(42, 25)

    expect(client.get).toHaveBeenCalledTimes(1)
    expect(client.get).toHaveBeenCalledWith('/v2/reading-lists/42/cblCandidates', {
      params: { page_size: '25' },
    })
    expect(String(client.get.mock.calls[0][0])).not.toContain('/v1/')
    expect(result).toEqual({
      list_id: 42,
      list_name: 'My List',
      input_entry_count: 2,
      input_confirmed_total: 1,
      input_missing_count: 1,
      input_conflict_count: 0,
      input_ids: ['4000-1'],
      candidates_total: 1,
      entries: [
        expect.objectContaining({ comicvine_issue_id: '4000-1', identity_status: 'confirmed' }),
        expect.objectContaining({ comicvine_issue_id: null, identity_status: 'missing' }),
      ],
      candidates: [{ ...comparisonMatchFixture, declared_issue_count: null, order_status: 'same_order' }],
    })
    expect(result).not.toHaveProperty('page')
    expect(result).not.toHaveProperty('page_size')
    expect(result).not.toHaveProperty('total')
    expect(result).not.toHaveProperty('next_page_token')
    expect(result).not.toHaveProperty('has_next')
  })

  it('requests the default page size and coerces unknown identity_status values to missing', async () => {
    client.get.mockResolvedValue({
      ...candidatesPage,
      entries: [
        { ...candidatesPage.entries[0], identity_status: 'mystery', comicvine_issue_id: undefined },
      ],
    })

    const result = await cblSourcesApi.readingListCandidates(42)

    expect(client.get).toHaveBeenCalledWith('/v2/reading-lists/42/cblCandidates', {
      params: { page_size: '50' },
    })
    expect(result.entries[0].identity_status).toBe('missing')
    expect(result.entries[0].comicvine_issue_id).toBeNull()
  })
})

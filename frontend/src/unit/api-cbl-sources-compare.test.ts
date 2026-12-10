import { beforeEach, describe, expect, it } from 'vitest'

import { createCblSourcesApi } from '../services/api-cbl-sources'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const cblSourcesApi = createCblSourcesApi(client)

describe('cblSourcesApi compare/candidates v2 (#6501)', () => {
  beforeEach(() => {
    client.get.mockReset()
    client.post.mockReset()
  })

  it('posts compare requests to the v2 endpoint and maps the response to UI types', async () => {
    client.post.mockResolvedValue({
      comicvine_issue_ids: ['4000-1', '4000-2'],
      input_total: 2,
      candidates_total: 1,
      candidates: [
        {
          source_list_id: 7,
          name: 'Infinity Gauntlet',
          source_path: 'Marvel Events/Infinity Gauntlet.cbl',
          source_repository: 'JoshCLWren/CBL-ReadingLists',
          declared_issue_count: undefined,
          matched_count: 2,
          missing_count: 0,
          extra_count: 5,
          coverage_ratio: 1,
          order_match_ratio: 1,
          order_status: 'unexpected',
          matched_issue_ids: ['4000-1', '4000-2'],
          missing_issue_ids: [],
        },
      ],
    })

    const result = await cblSourcesApi.compare(['4000-1', '4000-2'], 25)

    expect(client.post).toHaveBeenCalledWith(
      '/v2/cblSources:compare',
      { comicvine_issue_ids: ['4000-1', '4000-2'] },
      { params: { limit: '25' } },
    )
    expect(result).toEqual({
      comicvine_issue_ids: ['4000-1', '4000-2'],
      input_total: 2,
      candidates_total: 1,
      candidates: [
        {
          source_list_id: 7,
          name: 'Infinity Gauntlet',
          source_path: 'Marvel Events/Infinity Gauntlet.cbl',
          source_repository: 'JoshCLWren/CBL-ReadingLists',
          declared_issue_count: null,
          matched_count: 2,
          missing_count: 0,
          extra_count: 5,
          coverage_ratio: 1,
          order_match_ratio: 1,
          order_status: 'not_comparable',
          matched_issue_ids: ['4000-1', '4000-2'],
          missing_issue_ids: [],
        },
      ],
    })
  })

  it('reads reading-list candidates from the v2 endpoint and maps to UI types', async () => {
    client.get.mockResolvedValue({
      list_id: 9,
      list_name: 'My List',
      input_entry_count: 2,
      input_confirmed_total: 1,
      input_missing_count: 1,
      input_conflict_count: 0,
      input_ids: ['4000-1'],
      total: 1,
      page: 1,
      page_size: 50,
      total_pages: 1,
      has_next: false,
      has_previous: false,
      next_page_token: null,
      previous_page_token: null,
      entries: [
        {
          position: 1,
          issue_id: 10,
          series: 'X-Men',
          issue_number: '1',
          identity_status: 'confirmed',
          comicvine_issue_id: '4000-1',
        },
        {
          position: 2,
          issue_id: 11,
          series: 'X-Men',
          issue_number: '2',
          identity_status: 'weird',
          comicvine_issue_id: undefined,
        },
      ],
      candidates: [
        {
          source_list_id: 7,
          name: 'Infinity Gauntlet',
          source_path: 'Marvel Events/Infinity Gauntlet.cbl',
          source_repository: 'JoshCLWren/CBL-ReadingLists',
          declared_issue_count: 12,
          matched_count: 1,
          missing_count: 0,
          extra_count: 11,
          coverage_ratio: 1,
          order_match_ratio: 1,
          order_status: 'same_order',
          matched_issue_ids: ['4000-1'],
          missing_issue_ids: [],
        },
      ],
    })

    const result = await cblSourcesApi.readingListCandidates(9, 50)

    expect(client.get).toHaveBeenCalledWith('/v2/reading-lists/9/cblCandidates', {
      params: { page_size: '50' },
    })
    expect(result).toMatchObject({
      list_id: 9,
      list_name: 'My List',
      input_entry_count: 2,
      input_confirmed_total: 1,
      input_missing_count: 1,
      input_conflict_count: 0,
      input_ids: ['4000-1'],
      candidates_total: 1,
    })
    expect(result).not.toHaveProperty('total')
    expect(result.entries).toEqual([
      {
        position: 1,
        issue_id: 10,
        series: 'X-Men',
        issue_number: '1',
        identity_status: 'confirmed',
        comicvine_issue_id: '4000-1',
      },
      {
        position: 2,
        issue_id: 11,
        series: 'X-Men',
        issue_number: '2',
        identity_status: 'missing',
        comicvine_issue_id: null,
      },
    ])
    expect(result.candidates[0]).toMatchObject({
      source_list_id: 7,
      declared_issue_count: 12,
      order_status: 'same_order',
    })
  })
})

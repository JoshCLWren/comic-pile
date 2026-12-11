import { beforeEach, describe, expect, it } from 'vitest'

import { createCblSourcesApi } from '../services/api-cbl-sources'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const cblSourcesApi = createCblSourcesApi(client)

/** One native v2 comparison candidate, matching the generated contract. */
function nativeCandidate() {
  return {
    list_id: 7,
    list_name: 'Infinity Gauntlet',
    source_path: 'Marvel Events/Infinity Gauntlet.cbl',
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel Events/Infinity Gauntlet.cbl',
    revision_sha: 'abcdef1234567890',
    declared_issue_count: undefined,
    entries_total: 12,
    distinct_source_issues: 7,
    matched_input_count: 2,
    input_total: 2,
    matched_occurrence_count: 3,
    duplicate_match_count: 1,
    source_only_issue_count: 5,
    input_coverage_percentage: 100,
    source_coverage_percentage: 29,
    order_status: 'unexpected',
    order_pair_count: 1,
    order_disagreement_count: 0,
    matched_input_ids: ['4000-1', '4000-2'],
    missing_input_ids: [],
    score: 93,
  }
}

/** The UI contract `CBLSourceComparisonMatch` the CBL components consume. */
function uiCandidate() {
  return {
    list_id: 7,
    list_name: 'Infinity Gauntlet',
    source_path: 'Marvel Events/Infinity Gauntlet.cbl',
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel Events/Infinity Gauntlet.cbl',
    revision_sha: 'abcdef1234567890',
    declared_issue_count: null,
    entries_total: 12,
    distinct_source_issues: 7,
    matched_input_count: 2,
    input_total: 2,
    matched_occurrence_count: 3,
    duplicate_match_count: 1,
    source_only_issue_count: 5,
    input_coverage_percentage: 100,
    source_coverage_percentage: 29,
    order_status: 'not_comparable',
    order_pair_count: 1,
    order_disagreement_count: 0,
    matched_input_ids: ['4000-1', '4000-2'],
    missing_input_ids: [],
    score: 93,
  }
}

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
      candidates: [nativeCandidate()],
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
      candidates: [uiCandidate()],
    })
    expect(result.candidates[0]).not.toHaveProperty('name')
    expect(result.candidates[0]).not.toHaveProperty('matched_count')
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
          series_name: 'X-Men',
          issue_number: '1',
          identity_status: 'confirmed',
          comicvine_issue_id: '4000-1',
          comicvine_issue_ids: ['4000-1'],
        },
        {
          position: 2,
          issue_id: 11,
          series_name: 'X-Men',
          issue_number: '2',
          identity_status: 'weird',
          comicvine_issue_id: undefined,
          comicvine_issue_ids: [],
        },
      ],
      candidates: [nativeCandidate()],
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
    expect(result).not.toHaveProperty('page')
    expect(result.entries).toEqual([
      {
        position: 1,
        issue_id: 10,
        series_name: 'X-Men',
        issue_number: '1',
        identity_status: 'confirmed',
        comicvine_issue_id: '4000-1',
        comicvine_issue_ids: ['4000-1'],
      },
      {
        position: 2,
        issue_id: 11,
        series_name: 'X-Men',
        issue_number: '2',
        identity_status: 'missing',
        comicvine_issue_id: null,
        comicvine_issue_ids: [],
      },
    ])
    expect(result.entries[0]).not.toHaveProperty('series')
    expect(result.candidates[0]).toEqual(uiCandidate())
  })
})

import { beforeEach, describe, expect, it } from 'vitest'

import { createCblSourcesApi } from '../services/api-cbl-sources'
import type {
  CBLAdoptionPreview,
  CBLAdoptionPreviewEntry,
} from '../services/api-cbl-sources'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const cblSourcesApi = createCblSourcesApi(client)

/** The canonical catalog List query emitted by `browse`. */
interface BrowseParams {
  filter: string
  order_by: string
  page_size: number
  page_token?: string
}

/** One GET call recorded by the transport stub for a catalog browse. */
interface BrowseRequestConfig {
  params: BrowseParams
}

function entry(overrides: Partial<CBLAdoptionPreviewEntry>): CBLAdoptionPreviewEntry {
  return {
    cbl_position: 1,
    cbl_entry_id: 101,
    series_name: 'B.P.R.D.',
    issue_number: '1',
    series_group_id: 'bprd',
    adoption_class: 'existing',
    adoption_decision: 'included_existing',
    adopted: false,
    comicvine_issue_id: 'cv-1',
    comicvine_series_id: 'series-1',
    series_provider: 'comicvine',
    series_external_id: 'series-1',
    resolved_issue_id: 1,
    canonical_issue_id: 1,
    read_status: 'unread',
    read_at: null,
    resolution_status: 'resolved',
    is_duplicate_identity: false,
    ...overrides,
  }
}

// SAFETY: the preview fixture supplies only the fields the source list reads
const reviewedPreview = {
  source: {
    source_list_id: 42,
    source_repository: 'example/cbl',
    source_path: 'Dark Horse/BPRD/Plague of Frogs.cbl',
    content_hash: 'hash-42',
    revision_sha: 'abcdef1234567890',
  },
  entries: [
    entry({ cbl_position: 1, adoption_class: 'existing', adopted: true }),
    entry({
      cbl_position: 2,
      cbl_entry_id: 102,
      adoption_class: 'missing_importable',
      adoption_decision: 'would_create_missing',
      adopted: true,
    }),
    entry({
      cbl_position: 3,
      cbl_entry_id: 103,
      adoption_class: 'missing_importable',
      adoption_decision: 'excluded',
      adopted: false,
    }),
    entry({
      cbl_position: 4,
      cbl_entry_id: 104,
      adoption_class: 'ambiguous_unresolved',
      adoption_decision: 'unresolved',
      adopted: false,
    }),
  ],
} as CBLAdoptionPreview

describe('cblSourcesApi canonical v2 catalog reads (#5712)', () => {
  beforeEach(() => {
    client.get.mockReset()
  })

  it('discovers sources through the canonical List collection and unwraps items', async () => {
    const items = [
      {
        id: 7,
        name: 'JLI',
        source_path: 'DC/JLI/JLI.cbl',
        source_repository: 'JoshCLWren/CBL-ReadingLists',
        declared_issue_count: 10,
        content_hash: 'h-jli',
        revision_sha: 'rev-1',
      },
    ]
    client.get.mockResolvedValue({ items, total: 1, catalog_total: 1 })

    await expect(cblSourcesApi.discover('  JLI  ', 10)).resolves.toEqual(items)
    expect(client.get).toHaveBeenCalledWith('/v2/cblSources', {
      params: { filter: 'q:JLI', order_by: 'name', page_size: 10 },
    })
  })

  it('uses the whole-catalog filter for an empty discovery term', async () => {
    client.get.mockResolvedValue({ items: [], total: 0 })

    await cblSourcesApi.discover('   ')
    expect(client.get).toHaveBeenCalledWith('/v2/cblSources', {
      params: { filter: 'all', order_by: 'name', page_size: 25 },
    })
  })

  it('encodes folder browse positions as opaque page tokens, never a page parameter', async () => {
    client.get.mockResolvedValue({ items: [], folders: [], total: 0 })

    await cblSourcesApi.browse({ folder: 'DC/Marvel', page: 3, pageSize: 25 })
    // SAFETY: `browse` makes exactly one GET whose config is a BrowseRequestConfig.
    const [path, config] = client.get.mock.calls[0] as [string, BrowseRequestConfig]
    expect(path).toBe('/v2/cblSources')
    expect(config.params.filter).toBe('folder:DC/Marvel')
    expect(config.params.order_by).toBe('name')
    expect(config.params.page_size).toBe(25)
    expect('page' in config.params).toBe(false)
    const token = String(config.params.page_token)
    expect(token).not.toContain('=')
    expect(atob(token)).toBe(JSON.stringify({ p: 3, f: 'folder:DC/Marvel', o: 'name', s: 25 }))
  })

  it('canonicalizes the root folder so page 2 tokens match the server filter', async () => {
    client.get.mockResolvedValue({ items: [], folders: [], total: 0 })

    await cblSourcesApi.browse({ page: 2, pageSize: 25 })
    // SAFETY: `browse` makes exactly one GET whose config is a BrowseRequestConfig.
    const [, config] = client.get.mock.calls[0] as [string, BrowseRequestConfig]
    expect(config.params.filter).toBe('folder:')
    const token = String(config.params.page_token)
    expect(JSON.parse(atob(token))).toEqual({ p: 2, f: 'folder:', o: 'name', s: 25 })
  })

  it('turns a search query into a catalog-wide filter and ignores folder scope', async () => {
    client.get.mockResolvedValue({ items: [], folders: [], total: 0 })

    await cblSourcesApi.browse({ folder: 'DC', query: '  Secret Wars ', page: 1 })
    // SAFETY: `browse` makes exactly one GET whose config is a BrowseRequestConfig.
    const [, config] = client.get.mock.calls[0] as [string, BrowseRequestConfig]
    expect(config.params.filter).toBe('q:Secret Wars')
    expect(config.params.page_token).toBeUndefined()
  })

  it('encodes non-ASCII search filters as UTF-8 bytes in the opaque token', async () => {
    client.get.mockResolvedValue({ items: [], folders: [], total: 0 })

    await cblSourcesApi.browse({ query: 'Café', page: 2, pageSize: 25 })
    // SAFETY: `browse` makes exactly one GET whose config is a BrowseRequestConfig.
    const [, config] = client.get.mock.calls[0] as [string, BrowseRequestConfig]
    expect(config.params.filter).toBe('q:Café')
    const token = String(config.params.page_token)
    const bytes = Uint8Array.from(atob(token), (char) => char.charCodeAt(0))
    expect(new TextDecoder().decode(bytes)).toBe(
      JSON.stringify({ p: 2, f: 'q:Café', o: 'name', s: 25 }),
    )
  })

  it('reads detail and exact occurrences from the canonical v2 resources', async () => {
    client.get.mockResolvedValue({ id: 42 })
    await cblSourcesApi.detail(42, { offset: 10, limit: 100 })
    expect(client.get).toHaveBeenCalledWith('/v2/cblSources/42', {
      params: { offset: 10, limit: 100 },
    })

    client.get.mockResolvedValue({ occurrences: [] })
    await cblSourcesApi.findByComicvineIssue('4000-123', { limit: 25 })
    expect(client.get).toHaveBeenCalledWith('/v2/cblOccurrences', {
      params: { filter: 'comicvine_issue_id:4000-123', limit: 25 },
    })
  })
})

describe('cblSourcesApi.commit', () => {
  beforeEach(() => {
    client.post.mockReset()
    client.post.mockResolvedValue({
      id: 77,
      reused_positions: [1],
      created_positions: [2],
      excluded_positions: [3],
      unresolved_positions: [4],
    })
  })

  it('targets the selected Reading Plan and maps series choices plus entry overrides', async () => {
    const result = await cblSourcesApi.commit(42, 77, reviewedPreview, {
      series_decisions: { bprd: false },
      entry_decisions: { '102': true, '103': false },
    })

    expect(result).toEqual({
      id: 77,
      reused_positions: [1],
      created_positions: [2],
      excluded_positions: [3],
      unresolved_positions: [4],
    })
    expect(client.post).toHaveBeenCalledWith(
      '/v2/reading-lists/42/reading-plans/77/adoption-commits',
      {
        entry_decisions: { '102': 'include', '103': 'exclude' },
        series_decisions: [],
        series_overrides: [
          { cbl_position: 1, decision: 'exclude' },
          { cbl_position: 4, decision: 'exclude' },
        ],
        overlap_decisions: [],
        content_hash: 'hash-42',
        revision_sha: 'abcdef1234567890',
      },
      { timeout: 60_000 },
    )
  })

  it('carries the reader-approved series overlap decisions into the commit (#4020)', async () => {
    await cblSourcesApi.commit(42, 77, reviewedPreview, {
      series_decisions: {},
      entry_decisions: {},
      overlap_decisions: [{ overlap_id: 'mister-miracle|jli', choice: 'continue_series' }],
    })

    expect(client.post).toHaveBeenCalledWith(
      '/v2/reading-lists/42/reading-plans/77/adoption-commits',
      expect.objectContaining({
        overlap_decisions: [{ overlap_id: 'mister-miracle|jli', choice: 'continue_series' }],
      }),
      { timeout: 60_000 },
    )
  })

  it('expands colliding series_name groups into distinct position overrides', async () => {
    // SAFETY: the colliding-preview fixture supplies only the fields the dedupe check reads
    const collidingPreview = {
      ...reviewedPreview,
      entries: [
        entry({
          cbl_position: 1,
          cbl_entry_id: 201,
          series_name: 'Shared Title',
          series_group_id: 'shared-2001',
        }),
        entry({
          cbl_position: 2,
          cbl_entry_id: 202,
          series_name: 'Shared Title',
          series_group_id: 'shared-2010',
        }),
      ],
    } as CBLAdoptionPreview

    await cblSourcesApi.commit(42, 77, collidingPreview, {
      series_decisions: { 'shared-2001': true, 'shared-2010': false },
      entry_decisions: {},
    })

    expect(client.post).toHaveBeenCalledWith(
      '/v2/reading-lists/42/reading-plans/77/adoption-commits',
      expect.objectContaining({
        series_decisions: [],
        series_overrides: [
          { cbl_position: 1, decision: 'include' },
          { cbl_position: 2, decision: 'exclude' },
        ],
      }),
      { timeout: 60_000 },
    )
  })
})

describe('cblSourcesApi.commitNew', () => {
  beforeEach(() => {
    client.post.mockReset()
    client.post.mockResolvedValue({
      id: 78,
      name: 'Dark Horse/BPRD/Plague of Frogs.cbl',
      reused_positions: [1],
      created_positions: [2],
      excluded_positions: [3],
      unresolved_positions: [4],
    })
  })

  it('posts to the plan-creating adoption route with the same override payload', async () => {
    const result = await cblSourcesApi.commitNew(42, reviewedPreview, {
      series_decisions: { bprd: false },
      entry_decisions: { '102': true },
    })

    expect(result).toEqual({
      id: 78,
      name: 'Dark Horse/BPRD/Plague of Frogs.cbl',
      reused_positions: [1],
      created_positions: [2],
      excluded_positions: [3],
      unresolved_positions: [4],
    })
    expect(client.post).toHaveBeenCalledWith(
      '/v2/reading-lists/42/adoption-commits',
      {
        entry_decisions: { '102': 'include' },
        series_decisions: [],
        series_overrides: [
          { cbl_position: 1, decision: 'exclude' },
          { cbl_position: 3, decision: 'exclude' },
          { cbl_position: 4, decision: 'exclude' },
        ],
        overlap_decisions: [],
        content_hash: 'hash-42',
        revision_sha: 'abcdef1234567890',
      },
      { timeout: 60_000 },
    )
  })
})

describe('cblSourcesApi.commitSource', () => {
  beforeEach(() => {
    client.post.mockReset()
    client.post.mockResolvedValue({
      id: 78,
      name: 'Dark Horse/BPRD/Plague of Frogs.cbl',
      custom_cbl_list_id: 900,
      list_version: 4,
      reused_positions: [1],
      created_positions: [2],
      excluded_positions: [3],
      unresolved_positions: [4],
    })
  })

  it('sends the owned list version and idempotency key for a source-linked update', async () => {
    const result = await cblSourcesApi.commitSource(42, reviewedPreview, {
      series_decisions: {},
      entry_decisions: {},
      list_version: 3,
      idempotency_key: '42:attempt-1',
    })

    expect(result.custom_cbl_list_id).toBe(900)
    expect(client.post).toHaveBeenCalledWith(
      '/v2/reading-lists/42/adoption-commits',
      expect.objectContaining({
        list_version: 3,
        idempotency_key: '42:attempt-1',
        content_hash: 'hash-42',
        revision_sha: 'abcdef1234567890',
      }),
      { timeout: 60_000 },
    )
  })

  it('keeps a rechecked issue inside an excluded volume out of the position overrides', async () => {
    await cblSourcesApi.commitSource(42, reviewedPreview, {
      series_decisions: { bprd: false },
      entry_decisions: { '101': true },
    })
    // SAFETY: test double captures the JSON body passed to the mock client.
    const payload = client.post.mock.calls[0][1] as {
      entry_decisions: Record<string, string>
      series_overrides: Array<{ cbl_position: number; decision: string }>
    }
    expect(payload.entry_decisions).toEqual({ '101': 'include' })
    expect(payload.series_overrides).toEqual([
      { cbl_position: 2, decision: 'exclude' },
      { cbl_position: 3, decision: 'exclude' },
      { cbl_position: 4, decision: 'exclude' },
    ])
  })

  it('omits the guards on a first add so the server creates the canonical list', async () => {
    await cblSourcesApi.commitSource(42, reviewedPreview, {
      series_decisions: {},
      entry_decisions: {},
    })
    // SAFETY: test double captures the JSON body passed to the mock client.
    const payload = client.post.mock.calls[0][1] as {
      list_version?: number
      idempotency_key?: string
    }
    expect(payload).not.toHaveProperty('list_version')
    expect(payload).not.toHaveProperty('idempotency_key')
  })
})

describe('cblSourcesApi.compare (v2 endpoint)', () => {
  beforeEach(() => {
    client.post.mockReset()
  })

  it('calls the v2 compare endpoint and maps response to UI types', async () => {
    const nativeResponse = {
      comicvine_issue_ids: ['4000-1', '4000-2'],
      input_total: 2,
      candidates_total: 1,
      candidates: [
        {
          list_id: 7,
          list_name: 'JLI',
          source_path: 'DC/JLI/JLI.cbl',
          source_repository: 'JoshCLWren/CBL-ReadingLists',
          source_ref: 'JoshCLWren/CBL-ReadingLists:DC/JLI/JLI.cbl',
          revision_sha: 'rev-1',
          declared_issue_count: 10,
          entries_total: 10,
          distinct_source_issues: 8,
          matched_input_count: 2,
          input_total: 2,
          matched_occurrence_count: 2,
          duplicate_match_count: 0,
          source_only_issue_count: 6,
          input_coverage_percentage: 100,
          source_coverage_percentage: 25,
          order_status: 'same_order',
          order_pair_count: 1,
          order_disagreement_count: 0,
          matched_input_ids: ['4000-1', '4000-2'],
          missing_input_ids: [],
          score: 95,
        },
      ],
    }
    client.post.mockResolvedValue(nativeResponse)

    const result = await cblSourcesApi.compare(['4000-1', '4000-2'], 50)

    expect(client.post).toHaveBeenCalledWith(
      '/v2/cblSources:compare',
      { comicvine_issue_ids: ['4000-1', '4000-2'] },
      { params: { limit: '50' } },
    )
    expect(result).toEqual({
      comicvine_issue_ids: ['4000-1', '4000-2'],
      input_total: 2,
      candidates_total: 1,
      candidates: [
        {
          list_id: 7,
          list_name: 'JLI',
          source_path: 'DC/JLI/JLI.cbl',
          source_repository: 'JoshCLWren/CBL-ReadingLists',
          source_ref: 'JoshCLWren/CBL-ReadingLists:DC/JLI/JLI.cbl',
          revision_sha: 'rev-1',
          declared_issue_count: 10,
          order_status: 'same_order',
          distinct_source_issues: 8,
          duplicate_match_count: 0,
          entries_total: 10,
          input_coverage_percentage: 100,
          input_total: 2,
          matched_input_count: 2,
          matched_input_ids: ['4000-1', '4000-2'],
          matched_occurrence_count: 2,
          missing_input_ids: [],
          order_disagreement_count: 0,
          order_pair_count: 1,
          score: 95,
          source_coverage_percentage: 25,
          source_only_issue_count: 6,
        },
      ],
    })
  })

  it('maps order_status to not_comparable for unknown values', async () => {
    const nativeResponse = {
      comicvine_issue_ids: ['4000-1'],
      input_total: 1,
      candidates_total: 1,
      candidates: [
        {
          list_id: 8,
          list_name: 'Test',
          source_path: 'test.cbl',
          source_repository: 'test/repo',
          source_ref: 'test/repo:test.cbl',
          revision_sha: 'rev-2',
          declared_issue_count: 5,
          entries_total: 5,
          distinct_source_issues: 5,
          matched_input_count: 1,
          input_total: 1,
          matched_occurrence_count: 1,
          duplicate_match_count: 0,
          source_only_issue_count: 4,
          input_coverage_percentage: 100,
          source_coverage_percentage: 20,
          order_status: 'unknown',
          order_pair_count: 0,
          order_disagreement_count: 0,
          matched_input_ids: ['4000-1'],
          missing_input_ids: [],
          score: 50,
        },
      ],
    }
    client.post.mockResolvedValue(nativeResponse)

    const result = await cblSourcesApi.compare(['4000-1'])

    expect(result.candidates[0].order_status).toBe('not_comparable')
    expect(result.candidates[0].declared_issue_count).toBe(5)
    expect(result.candidates[0].distinct_source_issues).toBe(5)
  })

  it('maps null declared_issue_count to null', async () => {
    const nativeResponse = {
      comicvine_issue_ids: ['4000-1'],
      input_total: 1,
      candidates_total: 1,
      candidates: [
        {
          list_id: 9,
          list_name: 'Null Test',
          source_path: 'null.cbl',
          source_repository: 'test/repo',
          source_ref: 'test/repo:null.cbl',
          revision_sha: 'rev-3',
          declared_issue_count: null,
          entries_total: 5,
          distinct_source_issues: 5,
          matched_input_count: 1,
          input_total: 1,
          matched_occurrence_count: 1,
          duplicate_match_count: 0,
          source_only_issue_count: 4,
          input_coverage_percentage: 100,
          source_coverage_percentage: 20,
          order_status: 'reordered',
          order_pair_count: 1,
          order_disagreement_count: 1,
          matched_input_ids: ['4000-1'],
          missing_input_ids: [],
          score: 50,
        },
      ],
    }
    client.post.mockResolvedValue(nativeResponse)

    const result = await cblSourcesApi.compare(['4000-1'])

    expect(result.candidates[0].declared_issue_count).toBeNull()
    expect(result.candidates[0].order_status).toBe('reordered')
    expect(result.candidates[0].distinct_source_issues).toBe(5)
  })
})

describe('cblSourcesApi.readingListCandidates (v2 endpoint)', () => {
  beforeEach(() => {
    client.get.mockReset()
  })

  it('calls the v2 candidates endpoint and maps response to UI types', async () => {
    const nativeResponse = {
      list_id: 900,
      list_name: 'My Reading List',
      input_entry_count: 2,
      input_confirmed_total: 2,
      input_missing_count: 0,
      input_conflict_count: 0,
      input_ids: ['4000-1', '4000-2'],
      total: 1,
      page: 1,
      page_size: 50,
      total_pages: 1,
      has_next: false,
      has_previous: false,
      next_page_token: null,
      previous_page_token: null,
      candidates: [
        {
          list_id: 7,
          list_name: 'JLI',
          source_path: 'DC/JLI/JLI.cbl',
          source_repository: 'JoshCLWren/CBL-ReadingLists',
          source_ref: 'JoshCLWren/CBL-ReadingLists:DC/JLI/JLI.cbl',
          revision_sha: 'rev-1',
          declared_issue_count: 10,
          entries_total: 10,
          distinct_source_issues: 8,
          matched_input_count: 2,
          input_total: 2,
          matched_occurrence_count: 2,
          duplicate_match_count: 0,
          source_only_issue_count: 6,
          input_coverage_percentage: 100,
          source_coverage_percentage: 25,
          order_status: 'same_order',
          order_pair_count: 1,
          order_disagreement_count: 0,
          matched_input_ids: ['4000-1', '4000-2'],
          missing_input_ids: [],
          score: 95,
        },
      ],
      entries: [
        {
          position: 1,
          issue_id: 11,
          series_name: 'Justice League International',
          issue_number: '1',
          comicvine_issue_id: '4000-1',
          comicvine_issue_ids: ['4000-1'],
          identity_status: 'confirmed',
        },
        {
          position: 2,
          issue_id: 12,
          series_name: 'Justice League International',
          issue_number: '2',
          comicvine_issue_id: '4000-2',
          comicvine_issue_ids: ['4000-2'],
          identity_status: 'confirmed',
        },
      ],
    }
    client.get.mockResolvedValue(nativeResponse)

    const result = await cblSourcesApi.readingListCandidates(900, 50)

    expect(client.get).toHaveBeenCalledWith(
      '/v2/reading-lists/900/cblCandidates',
      { params: { page_size: '50' } },
    )
    expect(result).toEqual({
      list_id: 900,
      list_name: 'My Reading List',
      input_entry_count: 2,
      input_confirmed_total: 2,
      input_missing_count: 0,
      input_conflict_count: 0,
      input_ids: ['4000-1', '4000-2'],
      candidates_total: 1,
      candidates: [
        {
          list_id: 7,
          list_name: 'JLI',
          source_path: 'DC/JLI/JLI.cbl',
          source_repository: 'JoshCLWren/CBL-ReadingLists',
          source_ref: 'JoshCLWren/CBL-ReadingLists:DC/JLI/JLI.cbl',
          revision_sha: 'rev-1',
          declared_issue_count: 10,
          order_status: 'same_order',
          distinct_source_issues: 8,
          duplicate_match_count: 0,
          entries_total: 10,
          input_coverage_percentage: 100,
          input_total: 2,
          matched_input_count: 2,
          matched_input_ids: ['4000-1', '4000-2'],
          matched_occurrence_count: 2,
          missing_input_ids: [],
          order_disagreement_count: 0,
          order_pair_count: 1,
          score: 95,
          source_coverage_percentage: 25,
          source_only_issue_count: 6,
        },
      ],
      entries: [
        {
          position: 1,
          issue_id: 11,
          series_name: 'Justice League International',
          issue_number: '1',
          comicvine_issue_id: '4000-1',
          identity_status: 'confirmed',
        },
        {
          position: 2,
          issue_id: 12,
          series_name: 'Justice League International',
          issue_number: '2',
          comicvine_issue_id: '4000-2',
          identity_status: 'confirmed',
        },
      ],
    })
  })

  it('maps identity_status to missing for unknown values', async () => {
    const nativeResponse = {
      list_id: 901,
      list_name: 'Test List',
      input_entry_count: 1,
      input_confirmed_total: 0,
      input_missing_count: 1,
      input_conflict_count: 0,
      input_ids: ['4000-3'],
      total: 0,
      page: 1,
      page_size: 50,
      total_pages: 1,
      has_next: false,
      has_previous: false,
      next_page_token: null,
      previous_page_token: null,
      candidates: [],
      entries: [
        {
          position: 1,
          issue_id: 13,
          series_name: 'Unknown Series',
          issue_number: '1',
          comicvine_issue_id: '4000-3',
          comicvine_issue_ids: ['4000-3'],
          identity_status: 'unknown',
        },
      ],
    }
    client.get.mockResolvedValue(nativeResponse)

    const result = await cblSourcesApi.readingListCandidates(901)

    expect(result.entries[0].identity_status).toBe('missing')
  })

  it('maps null comicvine_issue_id to null', async () => {
    const nativeResponse = {
      list_id: 902,
      list_name: 'Null Test List',
      input_entry_count: 1,
      input_confirmed_total: 0,
      input_missing_count: 1,
      input_conflict_count: 0,
      input_ids: ['4000-4'],
      total: 0,
      page: 1,
      page_size: 50,
      total_pages: 1,
      has_next: false,
      has_previous: false,
      next_page_token: null,
      previous_page_token: null,
      candidates: [],
      entries: [
        {
          position: 1,
          issue_id: 14,
          series_name: 'Null Series',
          issue_number: '1',
          comicvine_issue_id: null,
          comicvine_issue_ids: [],
          identity_status: 'missing',
        },
      ],
    }
    client.get.mockResolvedValue(nativeResponse)

    const result = await cblSourcesApi.readingListCandidates(902)

    expect(result.entries[0].comicvine_issue_id).toBeNull()
    expect(result.entries[0].identity_status).toBe('missing')
  })
})

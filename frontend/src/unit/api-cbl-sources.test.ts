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
        comicvine_issue_ids: [],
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

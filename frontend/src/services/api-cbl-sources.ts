import { defaultHttpClient, type HttpClient } from './httpClient'
import {
  CBL_OCCURRENCES_PATH,
  CBL_SOURCES_PATH,
  encodeSourcePageToken,
  sourceFilter,
  type SourceBrowseParams,
} from './cblSourcesQuery'
import type { ContinuityPlan } from './api-continuity-plans'
import type {
  CompareCblSourcesV2Request,
  CompareCblSourcesV2Response,
  GetReadingListCblCandidatesResponse,
} from '../generated/nativeV2Client'

export interface CBLSourceListDiscoveryItem {
  id: number
  name: string
  source_path: string
  source_repository: string
  declared_issue_count: number | null
  content_hash: string
  revision_sha: string
}

/**
 * One source list row inside the shared catalog. Structurally identical to the
 * Add-material discovery item, but produced by the folder/search catalog
 * endpoints so a browse page can be addressed by folder and page number.
 */
export type CBLCatalogListItem = CBLSourceListDiscoveryItem

/** One immediate child folder of a shared catalog folder. */
export interface CBLSourceFolder {
  name: string
  path: string
  direct_list_count: number
  total_list_count: number
}

/** One step in the root-through-folder breadcrumb trail. */
export interface CBLBreadcrumb {
  name: string
  path: string
}

/** One page of folder contents or catalog-wide search results. */
export interface CBLCatalogBrowsePage {
  scope: 'folder' | 'search'
  folder: string
  query: string | null
  breadcrumbs: CBLBreadcrumb[]
  folders: CBLSourceFolder[]
  items: CBLCatalogListItem[]
  page: number
  page_size: number
  /** Full match total for the applied folder/search scope, not this page's size. */
  total: number
  /** Whole active shared-catalog total used as the denominator for searches. */
  catalog_total: number
  total_pages: number
  has_next: boolean
  has_previous: boolean
}

/** Immediate subfolders of one catalog folder, with breadcrumbs and counts. */
export interface CBLFolderListing {
  folder: string
  breadcrumbs: CBLBreadcrumb[]
  folders: CBLSourceFolder[]
  direct_list_count: number
  total_list_count: number
}

export interface CBLSourceEntryDetail {
  position: number
  series_name: string
  issue_number: string
  volume_year: number | null
  publication_year: number | null
  comicvine_issue_id: string | null
  comicvine_volume_id: string | null
}

export interface CBLSourceListDetail {
  id: number
  name: string
  source_path: string
  source_repository: string
  source_ref: string
  declared_issue_count: number | null
  content_hash: string
  revision_sha: string
  entries_total: number
  entries_offset: number
  entries_limit: number
  entries: CBLSourceEntryDetail[]
}

export interface CBLComicvineOccurrence {
  list_id: number
  list_name: string
  source_path: string
  source_repository: string
  source_ref: string
  revision_sha: string
  position: number
  series_name: string
  issue_number: string
  volume_year: number | null
  publication_year: number | null
  comicvine_issue_id: string
  comicvine_volume_id: string | null
}

export interface CBLComicvineOccurrencePage {
  comicvine_issue_id: string
  occurrences_total: number
  lists_total: number
  occurrences_offset: number
  occurrences_limit: number
  occurrences: CBLComicvineOccurrence[]
}

export type CBLCoverageOrderStatus = 'same_order' | 'reordered' | 'not_comparable'

type NativeComparisonMatch = CompareCblSourcesV2Response['candidates'][number]

export interface CBLSourceComparisonMatch {
  list_id: number
  list_name: string
  source_path: string
  source_repository: string
  source_ref: string
  revision_sha: string
  declared_issue_count: number | null
  order_status: CBLCoverageOrderStatus
  distinct_source_issues: number
  duplicate_match_count: number
  entries_total: number
  input_coverage_percentage: number
  input_total: number
  matched_input_count: number
  matched_input_ids: string[]
  matched_occurrence_count: number
  missing_input_ids: string[]
  order_disagreement_count: number
  order_pair_count: number
  score: number
  source_coverage_percentage: number
  source_only_issue_count: number
}

export interface CBLSourceComparisonResponse {
  comicvine_issue_ids: string[]
  input_total: number
  candidates_total: number
  candidates: CBLSourceComparisonMatch[]
}

export type CBLReadingListIdentityStatus = 'confirmed' | 'missing' | 'conflict'

type NativeReadingListInputEntry = GetReadingListCblCandidatesResponse['entries'][number]

export interface CBLReadingListInputEntry {
  position: number
  issue_id: number
  series_name: string
  issue_number: string
  comicvine_issue_id: string | null
  identity_status: CBLReadingListIdentityStatus
}

export interface CBLReadingListCandidatesResponse {
  list_id: number
  list_name: string
  input_entry_count: number
  input_confirmed_total: number
  input_missing_count: number
  input_conflict_count: number
  input_ids: string[]
  candidates_total: number
  candidates: CBLSourceComparisonMatch[]
  entries: CBLReadingListInputEntry[]
}

function coverageOrderStatus(value: string): CBLCoverageOrderStatus {
  return value === 'same_order' || value === 'reordered' ? value : 'not_comparable'
}

function readingListIdentityStatus(value: string): CBLReadingListIdentityStatus {
  return value === 'confirmed' || value === 'conflict' ? value : 'missing'
}

function mapComparisonMatch(match: NativeComparisonMatch): CBLSourceComparisonMatch {
  return {
    list_id: match.list_id,
    list_name: match.list_name,
    source_path: match.source_path,
    source_repository: match.source_repository,
    source_ref: match.source_ref,
    revision_sha: match.revision_sha,
    declared_issue_count: match.declared_issue_count ?? null,
    order_status: coverageOrderStatus(match.order_status),
    distinct_source_issues: match.distinct_source_issues,
    duplicate_match_count: match.duplicate_match_count,
    entries_total: match.entries_total,
    input_coverage_percentage: match.input_coverage_percentage,
    input_total: match.input_total,
    matched_input_count: match.matched_input_count,
    matched_input_ids: match.matched_input_ids,
    matched_occurrence_count: match.matched_occurrence_count,
    missing_input_ids: match.missing_input_ids,
    order_disagreement_count: match.order_disagreement_count,
    order_pair_count: match.order_pair_count,
    score: match.score,
    source_coverage_percentage: match.source_coverage_percentage,
    source_only_issue_count: match.source_only_issue_count,
  }
}

function mapComparisonResponse(response: CompareCblSourcesV2Response): CBLSourceComparisonResponse {
  return {
    comicvine_issue_ids: response.comicvine_issue_ids,
    input_total: response.input_total,
    candidates_total: response.candidates_total,
    candidates: response.candidates.map(mapComparisonMatch),
  }
}

function mapCandidatesResponse(
  response: GetReadingListCblCandidatesResponse,
): CBLReadingListCandidatesResponse {
  return {
    list_id: response.list_id,
    list_name: response.list_name,
    input_entry_count: response.input_entry_count,
    input_confirmed_total: response.input_confirmed_total,
    input_missing_count: response.input_missing_count,
    input_conflict_count: response.input_conflict_count,
    input_ids: response.input_ids,
    candidates_total: response.total,
    candidates: response.candidates.map(mapComparisonMatch),
    entries: response.entries.map((entry) => ({
      position: entry.position,
      issue_id: entry.issue_id,
      series_name: entry.series_name,
      issue_number: entry.issue_number,
      comicvine_issue_id: entry.comicvine_issue_id ?? null,
      identity_status: readingListIdentityStatus(entry.identity_status),
    })),
  }
}

export type CBLAdoptionClass = 'existing' | 'missing_importable' | 'ambiguous_unresolved'
export type CBLAdoptionDecision =
  | 'included_existing'
  | 'would_create_missing'
  | 'awaiting_opt_in'
  | 'excluded'
  | 'unresolved'

export interface CBLAdoptionPreviewEntry {
  collection_excluded?: boolean
  collection_exclusion_reason?: string | null
  collection_exclusion_ids?: number[]
  cbl_position: number
  cbl_entry_id: number
  series_name: string
  issue_number: string
  series_group_id: string
  volume_year?: number | null
  publication_year?: number | null
  adoption_class: CBLAdoptionClass
  adoption_decision: CBLAdoptionDecision
  adopted: boolean
  comicvine_issue_id: string | null
  comicvine_series_id: string | null
  series_provider: string | null
  series_external_id: string | null
  resolved_issue_id: number | null
  canonical_issue_id: number | null
  read_status: string | null
  read_at: string | null
  resolution_status: string
  is_duplicate_identity: boolean
}

export interface CBLAdoptionPreview {
  source: {
    source_list_id: number
    source_repository: string
    source_path: string
    content_hash: string
    revision_sha: string
  }
  total_positions: number
  entries: CBLAdoptionPreviewEntry[]
  summary: {
    reused_existing_count: number
    missing_would_create_count: number
    excluded_count: number
    unresolved_count: number
    awaiting_opt_in_count: number
    final_adopted_count: number
    final_adopted_order: number[]
    reused_existing_positions: number[]
    missing_would_create_positions: number[]
    excluded_positions: number[]
    unresolved_positions: number[]
    awaiting_opt_in_positions: number[]
  }
}

/**
 * Result of a source-linked CBL adoption commit (#4022).
 *
 * `id`/`name` are the compatibility plan projection and must never be used as
 * the destination or identity of an adopted list. `custom_cbl_list_id` is the
 * stable reader-owned Reading List ID returned by the v2 commit endpoint.
 */
export interface CBLAdoptionCommitResult extends ContinuityPlan {
  custom_cbl_list_id?: number | null
  list_version?: number | null
  selections?: unknown | null
  overlap_decisions?: unknown | null
  reused_positions: number[]
  created_positions: number[]
  excluded_positions: number[]
  unresolved_positions: number[]
}

export interface CBLAdoptionPlanChoices {
  series_decisions: Record<string, boolean>
  entry_decisions: Record<string, boolean>
  /**
   * Series-level overlap answers, keyed by the server's stable overlap identity.
   * Optional because a source with no genuine overlap never asks (#4020), and
   * durable persistence for the answer belongs to the overlap-decision store.
   */
  overlap_decisions?: CBLOverlapDecision[]
  /** Version of the owned list last seen by the reader; guards a stale update. */
  list_version?: number | null
  /** Stable key so an ambiguous response can be retried without a double commit. */
  idempotency_key?: string | null
}

/** One reader-approved series overlap decision carried into the commit. */
export interface CBLOverlapDecision {
  overlap_id: string
  choice: 'protect_order' | 'continue_series'
}

/**
 * Build the CBL source service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every request.
 * @returns The CBL source service bound to `client`.
 */
export function createCblSourcesApi(client: HttpClient) {
  /**
   * Expand reader choices into the per-position override payload the commit
   * endpoints expect. Identity-aware group decisions are expanded so two runs
   * that share a series_name cannot collapse on the backend.
   */
  const commitPayload = (
    preview: CBLAdoptionPreview,
    choices: CBLAdoptionPlanChoices,
  ) => {
    const entriesById = new Map(
      preview.entries.map((entry) => [String(entry.cbl_entry_id), entry]),
    )
    // The commit applies `series_overrides` after the per-entry plan, so a
    // position-level override would defeat a rechecked issue inside an excluded
    // volume. Expand volume choices around explicit per-entry decisions only.
    const explicitPositions = new Set<number>()
    for (const entryId of Object.keys(choices.entry_decisions)) {
      const entry = entriesById.get(entryId)
      if (entry) explicitPositions.add(entry.cbl_position)
    }
    const overridesByPosition = new Map<number, 'include' | 'exclude'>()
    for (const [groupId, include] of Object.entries(choices.series_decisions)) {
      const decision = include ? 'include' : 'exclude'
      for (const entry of preview.entries) {
        if (entry.series_group_id === groupId && !explicitPositions.has(entry.cbl_position)) {
          overridesByPosition.set(entry.cbl_position, decision)
        }
      }
    }
    const seriesOverrides = [...overridesByPosition.entries()]
      .sort(([left], [right]) => left - right)
      .map(([cbl_position, decision]) => ({ cbl_position, decision }))
    const entryDecisions: Record<string, string> = Object.fromEntries(
      Object.entries(choices.entry_decisions).map(([entryId, include]) => [
        entryId,
        include ? 'include' : 'exclude',
      ]),
    )
    type CommitSourcePayload = {
      entry_decisions: Record<string, string>
      series_decisions: never[]
      series_overrides: Array<{ cbl_position: number; decision: 'include' | 'exclude' }>
      overlap_decisions: CBLOverlapDecision[]
      content_hash: string
      revision_sha: string
      list_version?: number | null
      idempotency_key?: string | null
    }
    const payload: CommitSourcePayload = {
      entry_decisions: entryDecisions,
      series_decisions: [],
      series_overrides: seriesOverrides,
      overlap_decisions: choices.overlap_decisions ?? [],
      content_hash: preview.source.content_hash,
      revision_sha: preview.source.revision_sha,
    }
    if (choices.list_version !== undefined && choices.list_version !== null) {
      payload.list_version = choices.list_version
    }
    if (choices.idempotency_key) {
      payload.idempotency_key = choices.idempotency_key
    }
    return payload
  }
  return {
    /**
     * Discover shared sources for the Add-material picker. The canonical List
     * collection returns a bounded page; callers receive only its items so the
     * existing picker contract stays an array.
     */
    discover: async (query: string, limit = 25) => {
      const page = await client.get<CBLCatalogBrowsePage>(CBL_SOURCES_PATH, {
        params: {
          filter: query.trim() ? `q:${query.trim()}` : 'all',
          order_by: 'name',
          page_size: limit,
        },
      })
      // SAFETY: `CBLCatalogListItem` is a structural alias of
      // `CBLSourceListDiscoveryItem`, so the List `items` already have the
      // caller's discovery contract without a cast.
      return page.items
    },
    /**
     * Read one page of the shared CBL catalog.
     *
     * A blank query browses the immediate contents of `folder` (root when
     * omitted). A non-blank query searches names and source paths across the
     * whole catalog, ignoring folder scope. The one-based browser position is
     * carried as an opaque `page_token`; the API bounds pages at 100 items and
     * `total`/`total_pages` still describe the whole matching set.
     */
    browse: (options: { folder?: string; query?: string; page?: number; pageSize?: number }) => {
      const page = options.page ?? 1
      const pageSize = options.pageSize ?? 50
      const filter = sourceFilter(options)
      const params: SourceBrowseParams = {
        filter,
        order_by: 'name',
        page_size: pageSize,
      }
      if (page > 1) {
        params.page_token = encodeSourcePageToken(page, filter, 'name', pageSize)
      }
      return client.get<CBLCatalogBrowsePage>(CBL_SOURCES_PATH, { params })
    },
    /** Read one shared source list and its ordered occurrences (read-only). */
    detail: (listId: number, options?: { offset?: number; limit?: number }) =>
      client.get<CBLSourceListDetail>(`${CBL_SOURCES_PATH}/${listId}`, {
        params: options,
      }),
    /** Find every shared source occurrence that holds one exact Comic Vine issue ID. */
    findByComicvineIssue: (
      comicvineIssueId: string,
      options?: { offset?: number; limit?: number },
    ) =>
      client.get<CBLComicvineOccurrencePage>(CBL_OCCURRENCES_PATH, {
        params: {
          filter: `comicvine_issue_id:${comicvineIssueId}`,
          ...options,
        },
      }),
    /** Rank shared sources by distinct coverage and relative order. */
    compare: async (comicvineIssueIds: string[], limit = 50) => {
      const response = await client.post<
        CompareCblSourcesV2Response,
        CompareCblSourcesV2Request['body']
      >(
        '/v2/cblSources:compare',
        { comicvine_issue_ids: comicvineIssueIds },
        { params: { limit: String(limit) } },
      )
      return mapComparisonResponse(response)
    },
    /** Compare one owned Reading List's confirmed identities to shared sources. */
    readingListCandidates: async (listId: number, pageSize = 50) => {
      const response = await client.get<GetReadingListCblCandidatesResponse>(
        `/v2/reading-lists/${listId}/cblCandidates`,
        { params: { page_size: String(pageSize) } },
      )
      return mapCandidatesResponse(response)
    },
    preview: (listId: number) =>
      client.get<CBLAdoptionPreview>(`/v1/issue-identity/cbl/${listId}/adoption-preview`),
    plan: (listId: number, choices: CBLAdoptionPlanChoices) =>
      client.post<CBLAdoptionPreview>(`/v1/issue-identity/cbl/${listId}/adoption-plan`, choices),
    /**
     * Targeted adoption into an existing plan, used only by the "add material"
     * surface of a plan the reader already owns (#4023 keeps that surface; the
     * standalone CBL browser uses source-linked `commitSource` instead).
     */
    commit: (
      listId: number,
      planId: number,
      preview: CBLAdoptionPreview,
      choices: CBLAdoptionPlanChoices,
    ) =>
      client.post<CBLAdoptionCommitResult>(
        `/v2/reading-lists/${listId}/reading-plans/${planId}/adoption-commits`,
        commitPayload(preview, choices),
        { timeout: 60_000 },
      ),
    /**
     * Source-linked, owner-scoped upsert into the reader's canonical Reading
     * List (#4022). The first add creates the owned list; an exact repeat or a
     * revised selection updates that same list ID. No plan ID participates in
     * identity or navigation.
     */
    commitSource: (
      listId: number,
      preview: CBLAdoptionPreview,
      choices: CBLAdoptionPlanChoices,
    ) =>
      client.post<CBLAdoptionCommitResult>(
        `/v2/reading-lists/${listId}/adoption-commits`,
        commitPayload(preview, choices),
        { timeout: 60_000 },
      ),
    /** @deprecated Use `commitSource`; the source-linked upsert is also an update. */
    commitNew: (
      listId: number,
      preview: CBLAdoptionPreview,
      choices: CBLAdoptionPlanChoices,
    ) =>
      client.post<CBLAdoptionCommitResult>(
        `/v2/reading-lists/${listId}/adoption-commits`,
        commitPayload(preview, choices),
        { timeout: 60_000 },
      ),
  }
}

export const cblSourcesApi = createCblSourcesApi(defaultHttpClient())

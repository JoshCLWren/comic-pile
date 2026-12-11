import { defaultHttpClient, type HttpClient } from './httpClient'
import {
  CBL_OCCURRENCES_PATH,
  CBL_SOURCES_PATH,
  encodeSourcePageToken,
  sourceFilter,
  type SourceBrowseParams,
} from './cblSourcesQuery'
import type { ContinuityPlan } from './api-continuity-plans'
import { createNativeV2Client } from '../generated/nativeV2Client'
import type { components } from '../generated/openapi'

/** Shared definition summary with the caller's own adoption state (#6288). */
export type GlobalCblDefinitionSummary = components['schemas']['GlobalCblDefinitionSummary']
/** Shared definition detail: authored entries plus unresolved evidence (#6288). */
export type GlobalCblDefinitionDetail = components['schemas']['GlobalCblDefinitionDetail']
/** One bounded page of shared definitions. */
export type GlobalCblDefinitionList = components['schemas']['GlobalCblDefinitionList']
/** Trusted authored edit body; `expected_revision` fences a stale read (#6288). */
export type GlobalCblDefinitionWrite = components['schemas']['GlobalCblDefinitionWrite']
/** One authored entry in a shared definition edit. */
export type GlobalCblEntryWrite = components['schemas']['GlobalCblEntryWrite']
/** Result of adopting (or re-adopting) a shared definition without cloning it. */
export type GlobalCblAdoption = components['schemas']['GlobalCblAdoption']
/** Result of a trusted authored edit and its adoption propagation (#6288). */
export type GlobalCblDefinitionEdit = components['schemas']['GlobalCblDefinitionEdit']
/** One unresolved comic reference with its durable evidence (#6288). */
export type GlobalCblUnresolvedReference = components['schemas']['GlobalCblUnresolvedReference']

/**
 * Identity-level reconciliation and personal-state delta report for one shared
 * definition (#6293). Mirrors the v2 wire shape; the reconciliation route is not
 * part of the generated native client, so it is read through the shared client.
 */
export interface GlobalCblIdentitySequenceEntry {
  position: number
  identity_key: string
  external_issue_identity_id: number | null
  issue_id: number | null
  is_checkpoint: boolean
  checkpoint_target_issue_ids: number[]
  gate: string
}

export interface GlobalCblPersonalStateEntry {
  identity_key: string
  external_issue_identity_id: number | null
  mapped_issue_id: number | null
  read_marker: unknown
  rating: number | null
  queue: unknown
  dependencies: unknown
  exclusion: unknown
  effective_eligibility: string
}

export interface GlobalCblPersonalStateDelta {
  identity_key: string
  changed: boolean
  snapshot: GlobalCblPersonalStateEntry | null
  live: GlobalCblPersonalStateEntry | null
}

export interface GlobalCblDefinitionReconciliationReport {
  definition_id: number
  definition_key: string
  name: string
  mode: string
  authority_user_id: number
  authority_custom_cbl_list_id: number | null
  source_cbl_source_list_id: number | null
  source_revision_sha: string | null
  source_content_hash: string | null
  migrated_ordered_identity_sequence: GlobalCblIdentitySequenceEntry[]
  live_ordered_identity_sequence: GlobalCblIdentitySequenceEntry[]
  identity_sequence_changed: boolean
  conflicts: Array<{
    id: number
    definition_id: number
    losing_custom_cbl_list_id: number
    winning_custom_cbl_list_id: number
    reason: string
    created_at: string
  }>
  adoption_count: number
  unresolved_definition_entries: GlobalCblUnresolvedReference[]
  unresolved_adopter_entries: GlobalCblUnresolvedReference[]
  personal_state: {
    has_snapshot: boolean
    snapshot_id: number | null
    captured_at: string | null
    difference_count: number
    deltas: GlobalCblPersonalStateDelta[]
  }
}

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

export interface CBLSourceComparisonMatch {
  list_id: number
  list_name: string
  source_path: string
  source_repository: string
  source_ref: string
  revision_sha: string
  declared_issue_count: number | null
  entries_total: number
  distinct_source_issues: number
  matched_input_count: number
  input_total: number
  matched_occurrence_count: number
  duplicate_match_count: number
  source_only_issue_count: number
  input_coverage_percentage: number
  source_coverage_percentage: number
  order_status: CBLCoverageOrderStatus
  order_pair_count: number
  order_disagreement_count: number
  matched_input_ids: string[]
  missing_input_ids: string[]
  score: number
}

export interface CBLSourceComparisonResponse {
  comicvine_issue_ids: string[]
  input_total: number
  candidates_total: number
  candidates: CBLSourceComparisonMatch[]
}

export type CBLReadingListIdentityStatus = 'confirmed' | 'missing' | 'conflict'

export interface CBLReadingListInputEntry {
  position: number
  issue_id: number
  series_name: string
  issue_number: string
  comicvine_issue_id: string | null
  comicvine_issue_ids: string[]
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
  entries: CBLReadingListInputEntry[]
  candidates_total: number
  candidates: CBLSourceComparisonMatch[]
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
    compare: (comicvineIssueIds: string[], limit = 50) =>
      client.post<CBLSourceComparisonResponse>(
        '/v1/issue-identity/cbl-sources/compare',
        { comicvine_issue_ids: comicvineIssueIds },
        { params: { limit } },
      ),
    /** Compare one owned Reading List's confirmed identities to shared sources. */
    readingListCandidates: (listId: number, limit = 50) =>
      client.get<CBLReadingListCandidatesResponse>(
        `/v1/issue-identity/reading-lists/${listId}/cbl-candidates`,
        { params: { limit } },
      ),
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

/**
 * Build the shared-definition (global CBL) service bound to an HTTP client (#6288).
 *
 * Definitions are shared, not cloned: adopting creates only the caller's
 * participation Reading List, and removing an adoption deletes only that
 * caller's participation. Authored edits are fenced by `expected_revision`.
 *
 * @param client - HTTP transport used for every request.
 * @returns The shared-definition API bound to `client`.
 */
export function createGlobalCblDefinitionsApi(client: HttpClient) {
  const nativeV2 = createNativeV2Client(client)
  return {
    /** One bounded page of shared definitions with the caller's adoption state. */
    list: (options?: { pageSize?: number; pageToken?: string | null }) =>
      nativeV2.listGlobalCblDefinitionsDocs({
        query: {
          page_size: options?.pageSize ?? undefined,
          page_token: options?.pageToken ?? undefined,
        },
      }),
    /** Full authored detail: entries, unresolved evidence, caller's pending references. */
    detail: (definitionId: number) =>
      nativeV2.getGlobalCblDefinitionDocs({ path: { definition_id: definitionId } }),
    /**
     * Trusted authored edit. `expected_revision` must match the revision last
     * read (409 `global_cbl_definition_revision_conflict` otherwise); only the
     * definition authority may edit (403 otherwise).
     */
    edit: (definitionId: number, body: GlobalCblDefinitionWrite) =>
      nativeV2.editGlobalCblDefinitionDocs({ path: { definition_id: definitionId }, body }),
    /** Adopt the shared definition without cloning it; idempotent per caller. */
    adopt: (definitionId: number) =>
      nativeV2.adoptGlobalCblDefinitionDocs({ path: { definition_id: definitionId } }),
    /** Remove only the caller's own adoption; the definition and other readers are untouched. */
    removeAdoption: (definitionId: number, adoptionId: number) =>
      nativeV2.removeGlobalCblAdoptionDocs({
        path: { definition_id: definitionId, adoption_id: adoptionId },
      }),
    /** Apply the caller's participation projection to one Reading Plan (#6290). */
    applyToPlan: (
      definitionId: number,
      adoptionId: number,
      planId: number,
      body: components['schemas']['GlobalCblParticipationApplyRequest'],
    ) =>
      nativeV2.applyGlobalCblParticipationDocs({
        path: { definition_id: definitionId, adoption_id: adoptionId, plan_id: planId },
        body,
      }),
    /** Identity-level reconciliation and personal-state delta report (#6293). */
    reconciliation: (definitionId: number) =>
      client.get<GlobalCblDefinitionReconciliationReport>(
        `/v2/globalCblDefinitions/${definitionId}/reconciliation`,
      ),
  }
}

export const globalCblDefinitionsApi = createGlobalCblDefinitionsApi(defaultHttpClient())

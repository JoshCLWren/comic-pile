import { getCredentialGeneration } from './api'
import type { components, paths } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'
import {
  CBL_OCCURRENCES_PATH,
  CBL_SOURCES_PATH,
  encodeSourcePageToken,
  sourceFilter,
  type SourceBrowseParams,
} from './cblSourcesQuery'

import {
  mapCandidatesResponse,
  mapComparisonResponse,
  type CBLReadingListCandidatesResponse,
  type CBLSourceComparisonResponse,
} from './api-cbl-sources-compare'

export type CBLSourceListDiscoveryItem = components['schemas']['CblSourceListDiscoveryItem']

type CblSourceDetailQuery = NonNullable<
  paths['/api/v2/cblSources/{source_id}']['get']['parameters']['query']
>
type CblOccurrencesQuery = NonNullable<
  paths['/api/v2/cblOccurrences']['get']['parameters']['query']
>

/**
 * One source list row inside the shared catalog. Structurally identical to the
 * Add-material discovery item, but produced by the folder/search catalog
 * endpoints so a browse page can be addressed by folder and page number.
 */
export type CBLCatalogListItem = components['schemas']['CBLCatalogListItem']

/** One immediate child folder of a shared catalog folder. */
export type CBLSourceFolder = components['schemas']['CBLSourceFolder']

/** One step in the root-through-folder breadcrumb trail. */
export type CBLBreadcrumb = components['schemas']['CBLBreadcrumb']

/** One page of folder contents or catalog-wide search results. */
export type CBLCatalogBrowsePage = components['schemas']['CBLCatalogBrowseResponse']

/** Immediate subfolders of one catalog folder, with breadcrumbs and counts. */
export type CBLFolderListing = components['schemas']['CBLFolderListingResponse']

export type CBLSourceEntryDetail = components['schemas']['CblSourceEntryDetail']

export type CBLSourceListDetail = components['schemas']['CblSourceListDetail']

export type CBLComicvineOccurrence = components['schemas']['CblComicvineOccurrence']

export type CBLComicvineOccurrencePage = components['schemas']['ListCblOccurrencesResponse']

export type {
  CBLCoverageOrderStatus,
  CBLReadingListCandidatesResponse,
  CBLReadingListIdentityStatus,
  CBLReadingListInputEntry,
  CBLSourceComparisonMatch,
  CBLSourceComparisonResponse,
} from './api-cbl-sources-compare'

/** One of the reader's existing lists related to a CBL source (#6946). */
export type CBLSourceReadingListRelationship =
  components['schemas']['CblSourceReadingListRelationship']

export type CBLSourceReadingListRelationshipsResponse =
  components['schemas']['CblSourceReadingListRelationshipsResponse']

export type CBLAdoptionClass = 'existing' | 'missing_importable' | 'ambiguous_unresolved'
export type CBLAdoptionDecision =
  | 'included_existing'
  | 'would_create_missing'
  | 'awaiting_opt_in'
  | 'excluded'
  | 'unresolved'

export type CBLAdoptionPreviewEntry = Omit<
  components['schemas']['CblAdoptionEntryResponse'],
  'adoption_class' | 'adoption_decision'
> & {
  adoption_class: CBLAdoptionClass
  adoption_decision: CBLAdoptionDecision
}

export type CBLAdoptionPreview = Omit<
  components['schemas']['CblAdoptionPreviewResponse'],
  'entries'
> & {
  entries: CBLAdoptionPreviewEntry[]
}

/**
 * Result of a source-linked CBL adoption commit (#4022).
 *
 * `custom_cbl_list_id` is the stable reader-owned Reading List ID returned by
 * the v2 commit endpoint and the only destination identity callers may use.
 */
export type CBLAdoptionCommitResult = components['schemas']['CblAdoptionCommitResponseWire']

function narrowAdoptionClass(value: string): CBLAdoptionClass {
  if (value === 'existing' || value === 'missing_importable') return value
  return 'ambiguous_unresolved'
}

function narrowAdoptionDecision(value: string): CBLAdoptionDecision {
  if (
    value === 'included_existing' ||
    value === 'would_create_missing' ||
    value === 'awaiting_opt_in' ||
    value === 'excluded'
  ) {
    return value
  }
  return 'unresolved'
}

function narrowAdoptionEntry(
  entry: components['schemas']['CblAdoptionEntryResponse'],
): CBLAdoptionPreviewEntry {
  return {
    ...entry,
    adoption_class: narrowAdoptionClass(entry.adoption_class),
    adoption_decision: narrowAdoptionDecision(entry.adoption_decision),
  }
}

function narrowAdoptionPreview(
  preview: components['schemas']['CblAdoptionPreviewResponse'],
): CBLAdoptionPreview {
  return {
    ...preview,
    entries: preview.entries.map(narrowAdoptionEntry),
  }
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
  choice: string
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
    const payload: components['schemas']['CblAdoptionCommitRequest'] = {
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
      const page = await typedOperation(client, 'get', CBL_SOURCES_PATH, {
        query: {
          filter: query.trim() ? `q:${query.trim()}` : 'all',
          order_by: 'name',
          page_size: String(limit),
        },
      })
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
      const query: SourceBrowseParams = {
        filter,
        order_by: 'name',
        page_size: String(pageSize),
      }
      if (page > 1) {
        query.page_token = encodeSourcePageToken(page, filter, 'name', pageSize)
      }
      return typedOperation(client, 'get', CBL_SOURCES_PATH, { query })
    },
    /** Read one shared source list and its ordered occurrences (read-only). */
    detail: (listId: number, options?: { offset?: number; limit?: number }) => {
      const query: CblSourceDetailQuery = {}
      if (options?.offset !== undefined) query.offset = String(options.offset)
      if (options?.limit !== undefined) query.limit = String(options.limit)
      return typedOperation(client, 'get', '/api/v2/cblSources/{source_id}', {
        path: { source_id: listId },
        query,
      })
    },
    /** Find every shared source occurrence that holds one exact Comic Vine issue ID. */
    findByComicvineIssue: (
      comicvineIssueId: string,
      options?: { offset?: number; limit?: number },
    ) => {
      const query: CblOccurrencesQuery = {
        filter: `comicvine_issue_id:${comicvineIssueId}`,
      }
      if (options?.offset !== undefined) query.offset = String(options.offset)
      if (options?.limit !== undefined) query.limit = String(options.limit)
      return typedOperation(client, 'get', CBL_OCCURRENCES_PATH, { query })
    },
    /** Rank shared sources by distinct coverage and relative order. */
    compare: async (comicvineIssueIds: string[], limit = 50) => {
      const response = await typedOperation(client, 'post', '/api/v2/cblSources:compare', {
        query: { limit: String(limit) },
        body: { comicvine_issue_ids: comicvineIssueIds },
      })
      return mapComparisonResponse(response)
    },
    /** Compare one owned Reading List's confirmed identities to shared sources. */
    readingListCandidates: async (listId: number, pageSize = 50) => {
      const response = await typedOperation(
        client,
        'get',
        '/api/v2/reading-lists/{list_id}/cblCandidates',
        {
          path: { list_id: listId },
          query: { page_size: String(pageSize) },
        },
      )
      return mapCandidatesResponse(response)
    },
    /**
     * Read the read-only adoption preview for one shared CBL source. The
     * registered v2 operation is the `adoptionPreview` singleton (#6503);
     * the kebab path the v1 route served is no longer served.
     */
    preview: async (listId: number) =>
      narrowAdoptionPreview(
        await typedOperation(client, 'get', '/api/v2/cblSources/{source_id}/adoptionPreview', {
          path: { source_id: listId },
        }),
      ),
    /**
     * Read the reader's own adopted definitions that match, overlap or are
     * explicitly linked to one shared CBL source (#6946). Read-only: the
     * response classifies each participation with the ordered identity
     * comparison and never implies a link the server did not store.
     */
    readingListRelationships: (listId: number) =>
      typedOperation(client, 'get', '/api/v2/cblSources/{source_id}/readingListRelationships', {
        path: { source_id: listId },
      }),
    /**
     * Compute an adoption plan from the reader's decisions through the
     * registered AIP-136 custom method `:planAdoption` (#6504). The custom
     * method rides the `{source_id}` segment, so the path is not kebab.
     */
    plan: async (listId: number, choices: CBLAdoptionPlanChoices) =>
      narrowAdoptionPreview(
        await typedOperation(client, 'post', '/api/v2/cblSources/{source_id}:planAdoption', {
          path: { source_id: listId },
          body: choices,
        }),
      ),
    /**
     * Source-linked, owner-scoped upsert into the reader's canonical Reading
     * List (#4022). The first add creates the owned list; an exact repeat or a
     * revised selection updates that same list ID. No plan ID participates in
     * identity or navigation.
     *
     * Replay safety (#7110): recovery must call this again with the exact
     * frozen `preview` and `choices` from the first attempt — same content
     * fingerprint, decisions, list version and idempotency key — so the
     * payload this builds is identical and the server replays its durable
     * receipt instead of committing a second, divergent adoption.
     */
    commitSource: (
      listId: number,
      preview: CBLAdoptionPreview,
      choices: CBLAdoptionPlanChoices,
    ) =>
      typedOperation(client, 'post', '/api/v2/reading-lists/{list_id}/adoption-commits', {
        path: { list_id: listId },
        body: commitPayload(preview, choices),
        config: {
          timeout: 60_000,
          skipAuthRefresh: true,
          requiredCredentialGeneration: getCredentialGeneration(),
        },
      }),
    /** @deprecated Use `commitSource`; the source-linked upsert is also an update. */
    commitNew: (
      listId: number,
      preview: CBLAdoptionPreview,
      choices: CBLAdoptionPlanChoices,
    ) =>
      typedOperation(client, 'post', '/api/v2/reading-lists/{list_id}/adoption-commits', {
        path: { list_id: listId },
        body: commitPayload(preview, choices),
        config: {
          timeout: 60_000,
          skipAuthRefresh: true,
          requiredCredentialGeneration: getCredentialGeneration(),
        },
      }),
  }
}

export const cblSourcesApi = createCblSourcesApi(defaultHttpClient())

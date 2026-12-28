import type {
  CBLAdoptionCommitResult,
  CBLAdoptionPreview,
  CBLAdoptionPreviewEntry,
  CBLCatalogBrowsePage,
  CBLSourceListDetail,
  CBLSourceListDiscoveryItem,
} from '../services/api-cbl-sources'
import type { CustomCBL } from '../services/api-custom-cbl'

export const source: CBLSourceListDiscoveryItem = {
  id: 7,
  name: 'Ultimate Universe',
  source_path: 'Ultimate.cbl',
  source_repository: 'JoshCLWren/CBL-ReadingLists',
  declared_issue_count: 4,
  content_hash: 'hash-1',
  revision_sha: 'abcdef1234567890',
}

export function browsePage(overrides: Partial<CBLCatalogBrowsePage> = {}): CBLCatalogBrowsePage {
  return {
    scope: 'folder',
    folder: '',
    query: null,
    breadcrumbs: [{ name: 'All shared reading lists', path: '' }],
    folders: [],
    items: [],
    page: 1,
    page_size: 50,
    total: 0,
    catalog_total: overrides.total ?? 0,
    total_pages: 0,
    has_next: false,
    has_previous: false,
    ...overrides,
  }
}

/** A search-scope page containing the shared source fixture. */
export function searchPage(term = 'ultimate', items = [source]): CBLCatalogBrowsePage {
  return browsePage({
    scope: 'search',
    query: term,
    breadcrumbs: [{ name: 'All shared reading lists', path: '' }],
    items,
    total: items.length,
    total_pages: items.length > 0 ? 1 : 0,
  })
}

export function entry(overrides: Partial<CBLAdoptionPreviewEntry>): CBLAdoptionPreviewEntry {
  return {
    cbl_position: 1,
    cbl_entry_id: 101,
    series_name: 'Ultimate Spider-Man',
    issue_number: '1',
    series_group_id: 'group-1',
    volume_year: null,
    publication_year: null,
    adoption_class: 'existing',
    adoption_decision: 'included_existing',
    adopted: true,
    comicvine_issue_id: '4000-1',
    comicvine_series_id: null,
    series_provider: 'comicvine',
    series_external_id: null,
    resolved_issue_id: 11,
    canonical_issue_id: 11,
    read_status: 'unread',
    read_at: null,
    resolution_status: 'resolved_via_comicvine_canonical',
    is_duplicate_identity: false,
    collection_excluded: false,
    collection_exclusion_ids: [],
    ...overrides,
  }
}

export function preview(overrides?: {
  entries?: CBLAdoptionPreviewEntry[]
  summary?: Partial<CBLAdoptionPreview['summary']>
  source?: Partial<CBLAdoptionPreview['source']>
}): CBLAdoptionPreview {
  const entries = overrides?.entries ?? [
    entry({}),
    entry({
      cbl_position: 2,
      cbl_entry_id: 102,
      issue_number: '2',
      adoption_class: 'missing_importable',
      adoption_decision: 'would_create_missing',
      adopted: true,
      resolved_issue_id: null,
      canonical_issue_id: null,
      resolution_status: 'no_owned_issue_for_comicvine_id',
    }),
  ]
  return {
    source: {
      source_list_id: 7,
      source_repository: 'JoshCLWren/CBL-ReadingLists',
      source_path: 'Ultimate.cbl',
      content_hash: 'hash-1',
      revision_sha: 'abcdef1234567890',
      ...overrides?.source,
    },
    total_positions: entries.length,
    entries,
    summary: {
      reused_existing_count: 1,
      missing_would_create_count: 1,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: 2,
      final_adopted_order: [1, 2],
      reused_existing_positions: [1],
      missing_would_create_positions: [2],
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
      ...overrides?.summary,
    },
  }
}

export function commitResult(
  overrides: Partial<CBLAdoptionCommitResult> = {},
): CBLAdoptionCommitResult {
  return {
    reused_positions: [],
    created_positions: [],
    excluded_positions: [],
    unresolved_positions: [],
    ...overrides,
  }
}

export function sourceDetail(listId: number): CBLSourceListDetail {
  return {
    id: listId,
    name: 'Ultimate Reading Order',
    source_path: 'Marvel/Ultimate.cbl',
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel/Ultimate.cbl',
    declared_issue_count: 2,
    content_hash: 'hash-1',
    revision_sha: 'abcdef1234567890',
    entries_total: 2,
    entries_offset: 0,
    entries_limit: 200,
    entries: [
      {
        position: 1,
        series_name: 'Ultimate Spider-Man',
        issue_number: '1',
        volume_year: null,
        publication_year: null,
        comicvine_issue_id: '4000-1',
        comicvine_volume_id: '4000-vol-1',
      },
      {
        position: 2,
        series_name: 'Ultimate Spider-Man',
        issue_number: '2',
        volume_year: null,
        publication_year: null,
        comicvine_issue_id: '4000-2',
        comicvine_volume_id: '4000-vol-1',
      },
    ],
  }
}

export function ownedList(overrides: Partial<CustomCBL> = {}): CustomCBL {
  return {
    id: 900,
    name: 'My Ultimate List',
    description: null,
    mode: 'strict',
    issue_count: 1,
    updated_at: '2026-01-01T00:00:00Z',
    user_id: 1,
    created_at: '2026-01-01T00:00:00Z',
    entries: [],
    list_version: 3,
    source_content_hash: 'hash-1',
    source_revision_sha: 'abcdef1234567890',
    selections: { entry_decisions: {}, series_decisions: {}, series_overrides: {} },
    overlap_decisions: [],
    ...overrides,
  }
}

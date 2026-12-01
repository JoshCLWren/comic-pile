// Shared CBL source/preview fixtures for the CustomCBLBuilder replacement suites.
export const globalSource = {
  id: 9001,
  name: 'Global Starman CBL',
  source_path: 'starman.cbl',
  source_repository: 'shared/cbls',
  declared_issue_count: 2,
  content_hash: 'review-hash',
  revision_sha: 'review-revision',
}
export type PreviewRow = {
  cbl_position: number
  cbl_entry_id: number
  series_name: string
  issue_number: string
  series_group_id: string
  adoption_class: string
  adoption_decision: string
  adopted: boolean
  resolved_issue_id: number | null
  resolution_status: string
  collection_excluded?: boolean
}
export function previewResponse(entries: PreviewRow[]) {
  return {
    source: {
      source_list_id: globalSource.id,
      source_repository: globalSource.source_repository,
      source_path: globalSource.source_path,
      content_hash: globalSource.content_hash,
      revision_sha: globalSource.revision_sha,
    },
    total_positions: entries.length,
    entries,
    summary: {
      reused_existing_count: 0,
      missing_would_create_count: 0,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: entries.length,
      final_adopted_order: entries.map((entry) => entry.cbl_position),
      reused_existing_positions: [],
      missing_would_create_positions: [],
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
    },
  }
}
export const waitingChange = {
  issue_id: 30001,
  issue_name: 'All-Star Comics #1',
  before_issue_ids: [],
  before_issue_names: [],
  after_issue_ids: [26360],
  after_issue_names: ['Starman #55'],
}
export const waitingConfirmationError = {
  isAxiosError: true,
  response: {
    status: 409,
    data: { detail: {
      code: 'reading_list_predecessor_confirmation_required',
      predecessor_changes: [waitingChange],
    } },
  },
}

/** Server preview returned by the v2 replacement preview endpoint. */
export const serverReplacementPreview = {
  target_list_id: 9,
  target_list_name: 'Starman into JSA',
  source_list_id: globalSource.id,
  content_hash: 'server-hash',
  revision_sha: 'server-revision',
  expected_updated_at: '2026-09-14T03:00:00Z',
  before: [],
  after: [],
  omitted_manual_issue_ids: [],
  unresolved_count: 0,
  // The generated schema types this server array as an opaque object.
  adoption_entries: [] as unknown as Record<string, never>,
  overlap_decisions: {},
}
/** Server result of a successful transactional replacement commit. */
export const commitResult = {
  target_list_id: 9,
  snapshot_id: 5,
  updated_at: '2026-09-14T03:10:00Z',
  applied_issue_ids: [],
  preserved_manual_issue_ids: [],
  replayed: false,
}

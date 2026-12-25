import { describe, expect, it } from 'vitest'

import type { CustomCBL } from '../services/api-custom-cbl'
import type { CBLAdoptionPreview, CBLAdoptionPreviewEntry } from '../services/api-cbl-sources'
import { buildReplacementModel } from '../utils/readingListReplacementModel'

const list: CustomCBL = {
  id: 9,
  name: 'Starman into JSA',
  description: null,
  mode: 'loose',
  issue_count: 2,
  updated_at: '2026-09-14T03:00:00Z',
  user_id: 1,
  created_at: '2026-09-14T03:00:00Z',
  entries: [
    {
      id: 1,
      position: 0,
      issue_id: 26360,
      thread_id: 180,
      series_name: 'Starman',
      issue_number: '55',
      status: 'unread',
      gate: 'none',
      skipped: false,
     // SAFETY: Type assertion is safe for test data
      checkpoint_target_issue_ids: [] as number[],
    },
    {
      id: 2,
      position: 1,
      issue_id: 30001,
      thread_id: 181,
      series_name: 'All-Star Comics',
      issue_number: '1',
      status: 'unread',
      gate: 'none',
      skipped: false,
     // SAFETY: Type assertion is safe for test data
      checkpoint_target_issue_ids: [] as number[],
    },
  ],
}

function sourceEntry(overrides: Partial<CBLAdoptionPreviewEntry>): CBLAdoptionPreviewEntry {
  return {
    cbl_position: 0,
    cbl_entry_id: 7,
    series_name: 'Starman',
    issue_number: '55',
    series_group_id: 'starman',
    adoption_class: 'existing',
    adoption_decision: 'included_existing',
    adopted: true,
    comicvine_issue_id: '4000-12345',
    comicvine_series_id: '4050-67890',
    series_provider: 'comicvine',
    series_external_id: '4050-67890',
    resolved_issue_id: 26360,
    canonical_issue_id: 26360,
    read_status: null,
    read_at: null,
    resolution_status: 'resolved',
    is_duplicate_identity: false,
    collection_excluded: false,
    collection_exclusion_ids: [],
    ...overrides,
  }
}

function adoptionPreview(entries: CBLAdoptionPreviewEntry[]): CBLAdoptionPreview {
  return {
    source: {
      source_list_id: 42,
      source_repository: 'local',
      source_path: '/catalog/starman.cbl',
      content_hash: 'hash-1',
      revision_sha: 'rev-1',
    },
    total_positions: entries.length,
    entries,
    summary: {
      reused_existing_count: 0,
      missing_would_create_count: 0,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: 0,
      final_adopted_order: [],
      reused_existing_positions: [],
      missing_would_create_positions: [],
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
    },
  }
}

describe('buildReplacementModel', () => {
  it('carries exact canonical, issue-number and Comic Vine identity onto both sides', () => {
    const model = buildReplacementModel(list, adoptionPreview([sourceEntry({})]))

    expect(model.before[0]).toMatchObject({ comicId: 26360, issueNumber: '55' })
    expect(model.after.find((entry) => entry.comicId === 26360)).toMatchObject({
      comicId: 26360,
      issueNumber: '55',
      comicvineIssueId: '4000-12345',
      comicvineSeriesId: '4050-67890',
      cblEntryId: 7,
      series_group_id: 'starman',
    })
  })

  it('keeps saved manual extras checked by default so they need an explicit opt-out', () => {
    const model = buildReplacementModel(list, adoptionPreview([sourceEntry({})]))
    const manual = model.after.find((entry) => entry.comicId === 30001)

    expect(manual).toMatchObject({
      included: true,
      manual: true,
      defaultIncluded: false,
      saved: true,
      issueNumber: '1',
    })
    expect(model.after.filter((entry) => entry.manual)).toHaveLength(1)
  })

  it('reports unresolved source material without guessing an identity', () => {
    const model = buildReplacementModel(
      list,
      adoptionPreview([
        sourceEntry({
          cbl_entry_id: 8,
          series_name: 'Mystery',
          issue_number: '?',
          adoption_class: 'ambiguous_unresolved',
          adoption_decision: 'unresolved',
          adopted: false,
          comicvine_issue_id: null,
          comicvine_series_id: null,
          resolved_issue_id: null,
          canonical_issue_id: null,
        }),
      ]),
    )

    expect(model.unresolvedCount).toBe(1)
    expect(model.after.some((entry) => entry.issueNumber === '?')).toBe(false)
  })

  it('does not project the same resolved issue twice when the source repeats it', () => {
    const model = buildReplacementModel(
      list,
      adoptionPreview([
        sourceEntry({ cbl_entry_id: 7, cbl_position: 0 }),
        sourceEntry({ cbl_entry_id: 9, cbl_position: 1 }),
      ]),
    )

    expect(model.after.filter((entry) => entry.comicId === 26360)).toHaveLength(1)
  })
})

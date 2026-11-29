import { beforeEach, describe, expect, it } from 'vitest'
import type { CBLAdoptionCommitResult, CBLAdoptionPreview } from '../services/api-cbl-sources'
import {
  canonicalListId,
  forgetOwnedCblList,
  parseCommittedOverlapDecisions,
  parseDecisionMap,
  readOwnedCblList,
  restoreCommittedChoices,
  restoreOverlapChoices,
  saveOwnedCblList,
} from '../utils/cblAdoptionOwnership'

function commitResult(overrides: Partial<CBLAdoptionCommitResult>): CBLAdoptionCommitResult {
  // SAFETY: test fixture only exercises canonicalListId's custom_cbl_list_id read.
  return { id: 0, ...overrides } as CBLAdoptionCommitResult
}

// SAFETY: preview fixture supplies the fields the ownership helpers read.
const preview = {
  source: {
    source_list_id: 7,
    source_repository: 'shared/cbls',
    source_path: 'Ultimate.cbl',
    content_hash: 'hash-1',
    revision_sha: 'rev-1',
  },
  total_positions: 3,
  entries: [
    {
      cbl_position: 1,
      cbl_entry_id: 101,
      series_name: 'Ultimate Spider-Man',
      issue_number: '1',
      series_group_id: 'volume-2001',
      adoption_class: 'existing',
      adoption_decision: 'included_existing',
      adopted: true,
      comicvine_issue_id: '4000-1',
      comicvine_series_id: '4000',
      series_provider: 'comicvine',
      series_external_id: '4000',
      resolved_issue_id: 11,
      canonical_issue_id: 11,
      volume_year: null,
      publication_year: null,
      read_status: 'unread',
      read_at: null,
      resolution_status: 'resolved',
      is_duplicate_identity: false,
    },
    {
      cbl_position: 2,
      cbl_entry_id: 102,
      series_name: 'Ultimate Spider-Man',
      issue_number: '2',
      series_group_id: 'volume-2001',
      adoption_class: 'existing',
      adoption_decision: 'included_existing',
      adopted: true,
      comicvine_issue_id: '4000-2',
      comicvine_series_id: '4000',
      series_provider: 'comicvine',
      series_external_id: '4000',
      resolved_issue_id: 12,
      canonical_issue_id: 12,
      volume_year: null,
      publication_year: null,
      read_status: 'read',
      read_at: '2026-11-20T00:00:00Z',
      resolution_status: 'resolved',
      is_duplicate_identity: false,
    },
    {
      cbl_position: 3,
      cbl_entry_id: 103,
      series_name: 'Another Series',
      issue_number: '1',
      series_group_id: 'volume-2010',
      adoption_class: 'existing',
      adoption_decision: 'included_existing',
      adopted: true,
      comicvine_issue_id: '5000-1',
      comicvine_series_id: '5000',
      series_provider: 'comicvine',
      series_external_id: '5000',
      resolved_issue_id: 13,
      canonical_issue_id: 13,
      volume_year: null,
      publication_year: null,
      read_status: 'unread',
      read_at: null,
      resolution_status: 'resolved',
      is_duplicate_identity: false,
    },
  ],
  summary: {
    reused_existing_count: 3,
    missing_would_create_count: 0,
    excluded_count: 0,
    unresolved_count: 0,
    awaiting_opt_in_count: 0,
    final_adopted_count: 3,
    final_adopted_order: [1, 2, 3],
    reused_existing_positions: [1, 2, 3],
    missing_would_create_positions: [],
    excluded_positions: [],
    unresolved_positions: [],
    awaiting_opt_in_positions: [],
  },
} as CBLAdoptionPreview

describe('cblAdoptionOwnership', () => {
  beforeEach(() => localStorage.clear())

  it('restores a whole-volume exclusion and a single rechecked issue', () => {
    const restored = restoreCommittedChoices(preview, {
      entry_decisions: { '101': 'include' },
      series_overrides: { '1': 'exclude', '2': 'exclude', '3': 'exclude' },
    })
    expect(restored).toEqual({
      series: { 'volume-2001': false, 'volume-2010': false },
      entries: { '101': true },
    })
  })

  it('does not turn one unchecked issue into a whole-volume exclusion', () => {
    const restored = restoreCommittedChoices(preview, {
      entry_decisions: { '101': 'exclude' },
      series_overrides: {},
    })
    expect(restored).toEqual({
      series: {},
      entries: { '101': false },
    })
  })

  it('decodes boolean and legacy string decisions and ignores unknown values', () => {
    expect(parseDecisionMap({
      included: true,
      excluded: false,
      legacyInclude: 'include',
      legacyExclude: 'exclude',
      unknownString: 'maybe',
      number: 1,
      nil: null,
    })).toEqual({
      included: true,
      excluded: false,
      legacyInclude: true,
      legacyExclude: false,
    })
    expect(parseDecisionMap(null)).toEqual({})
  })

  it('records a uniform volume decision as a series choice', () => {
    const restored = restoreCommittedChoices(preview, {
      series_overrides: { '1': 'exclude', '2': 'exclude' },
    })
    expect(restored.series['volume-2001']).toBe(false)
    expect(restored.entries).toEqual({})
  })

  it('ignores malformed committed documents and invalid overlap answers', () => {
    expect(restoreCommittedChoices(preview, null)).toEqual({ series: {}, entries: {} })
    expect(restoreOverlapChoices([{ overlap_id: 'pair-1', choice: 'keep_both' }])).toEqual({})
    expect(restoreOverlapChoices([{ overlap_id: 'pair-1', choice: 'continue_series' }])).toEqual({
      'pair-1': 'continue_series',
    })
  })

  it('uses only the canonical list ID, never the compatibility plan ID', () => {
    expect(canonicalListId(commitResult({ id: 42, custom_cbl_list_id: 900 }))).toBe(900)
    expect(canonicalListId(commitResult({ id: 42 }))).toBeNull()
    expect(canonicalListId(commitResult({ id: 42, custom_cbl_list_id: 0 }))).toBeNull()
  })

  it('stores a committed pointer by source and removes it on stale revision', () => {
    const link = {
      sourceId: 7,
      listId: 900,
      listVersion: 3,
      contentHash: 'hash-1',
      revisionSha: 'rev-1',
    }
    saveOwnedCblList(link)
    expect(readOwnedCblList(7)).toEqual(link)
    expect(readOwnedCblList(8)).toBeNull()
    forgetOwnedCblList(7)
    expect(readOwnedCblList(7)).toBeNull()
  })

  it('ignores malformed stored links and corrupted storage', () => {
    localStorage.setItem('comicpile.cbl-adoption-owned-lists.v1', '{not json')
    expect(readOwnedCblList(7)).toBeNull()

    localStorage.setItem('comicpile.cbl-adoption-owned-lists.v1', JSON.stringify({
      '7': { sourceId: 7, listId: 900, listVersion: 3, contentHash: 'h', revisionSha: 'r' },
      '8': { sourceId: 'bad', listId: 1, listVersion: 1, contentHash: 'h', revisionSha: 'r' },
      '9': { sourceId: 9, listId: 9, listVersion: 0, contentHash: 'h', revisionSha: 1 },
    }))
    expect(readOwnedCblList(7)).toEqual({
      sourceId: 7,
      listId: 900,
      listVersion: 3,
      contentHash: 'h',
      revisionSha: 'r',
    })
    expect(readOwnedCblList(8)).toBeNull()
    expect(readOwnedCblList(9)).toBeNull()
  })

  it('filters malformed committed overlap decisions', () => {
    expect(parseCommittedOverlapDecisions(null)).toBeNull()
    expect(parseCommittedOverlapDecisions([
      { overlap_id: 'a', choice: 'continue_series' },
      'bad',
      { overlap_id: 1, choice: 'continue_series' },
      { overlap_id: 'b', choice: 2 },
      { overlap_id: 'c', choice: 'keep_both' },
    ])).toEqual([
      { overlap_id: 'a', choice: 'continue_series' },
      { overlap_id: 'c', choice: 'keep_both' },
    ])
  })
})

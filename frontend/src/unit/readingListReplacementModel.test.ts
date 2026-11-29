import { describe, expect, it } from 'vitest'
import type { ReplacementPreviewResponse } from '../services/api-custom-cbl'
import { buildReplacementModel } from '../utils/readingListReplacementModel'

/** Named hand-built override fields for one native v2 preview fixture. */
interface PreviewFixtureFields {
  target_list_id?: number
  target_list_name?: string
  source_list_id?: number
  content_hash?: string
  revision_sha?: string
  expected_updated_at?: string
  before?: object[]
  after?: object[]
  omitted_manual_issue_ids?: number[]
  unresolved_count?: number
  adoption_entries?: object[] | null
  overlap_decisions?: unknown
}

/**
 * Build a minimal server preview fixture. The generated schema types its JSON
 * columns as `Record<string, never>`, so the hand-built wire shape is asserted
 * once here rather than chained through every case.
 */
function previewFixture(overrides: PreviewFixtureFields = {}): ReplacementPreviewResponse {
  const value = {
    target_list_id: 9,
    target_list_name: 'Alpha',
    source_list_id: 101,
    content_hash: 'hash-101',
    revision_sha: 'revision-101',
    expected_updated_at: '2026-11-28T00:00:00Z',
    before: [],
    after: [],
    omitted_manual_issue_ids: [],
    unresolved_count: 0,
    adoption_entries: [],
    overlap_decisions: [],
    ...overrides,
  }
  // SAFETY: every field above mirrors the native v2 replacement preview wire contract.
  return value as never
}

describe('buildReplacementModel', () => {
  it('skips malformed adoption entries and keeps valid rows', () => {
    // SAFETY: this fixture deliberately supplies malformed adoption rows to prove
    // buildReplacementModel skips them; the model validates each row before use.
    const model = buildReplacementModel({
      target_list_id: 7,
      target_list_name: 'Alpha',
      source_list_id: 1,
      content_hash: 'h',
      revision_sha: 'r',
      expected_updated_at: '2026-11-28T00:00:00Z',
      before: [],
      after: [],
      omitted_manual_issue_ids: [],
      unresolved_count: 0,
      adoption_entries: [
        null,
        { cbl_position: 'bad', cbl_entry_id: 1, series_name: 'X', issue_number: '1', series_group_id: 'g' },
        {
          cbl_position: 0,
          cbl_entry_id: 2,
          series_name: 'Valid',
          issue_number: '1',
          series_group_id: 'g2',
          comicvine_issue_id: 'cv-1',
          comicvine_series_id: 'cv-s-1',
          resolved_issue_id: 10,
          adopted: true,
        },
      ],
      overlap_decisions: [],
    } as never)

    expect(model.adoptionByIssue.get(10)?.comicvine_issue_id).toBe('cv-1')
    expect(model.adoptionByIssue.size).toBe(1)
  })

  it('treats a non-array adoption document as no decisions', () => {
    const model = buildReplacementModel(previewFixture({ adoption_entries: null }))
    expect(model.adoptionByIssue.size).toBe(0)
  })

  it('maps gate intents and carries exact Comic Vine identity and numeric years', () => {
    const model = buildReplacementModel(previewFixture({
      before: [
        {
          issue_id: 26360, position: 0, series_name: 'Starman', issue_number: '55',
          gate: 'hold', skipped: false, saved: true, manual: false,
        },
        {
          issue_id: 30002, position: 1, series_name: 'JSA', issue_number: '1',
          gate: 'none', skipped: false, saved: true, manual: false,
        },
      ],
      after: [
        {
          issue_id: 30002, position: 1, series_name: 'JSA', issue_number: '1',
          gate: 'after_previous', skipped: true, saved: true, manual: false,
        },
      ],
      adoption_entries: [
        {
          cbl_position: 0, cbl_entry_id: 1, series_name: 'Starman', issue_number: '55',
          series_group_id: 'starman', comicvine_issue_id: '4050-1', comicvine_series_id: '4050',
          resolved_issue_id: 26360, volume_year: 2001, publication_year: 2002, adopted: true,
        },
        {
          cbl_position: 1, cbl_entry_id: 2, series_name: 'JSA', issue_number: '1',
          series_group_id: 'jsa', comicvine_issue_id: '4051-1', comicvine_series_id: '4051',
          resolved_issue_id: 30002, volume_year: null, publication_year: 2010, adopted: true,
        },
      ],
    }))

    expect(model.before[0]).toMatchObject({
      gate: 'hold', comicvineIssueId: '4050-1', comicvineSeriesId: '4050', saved: true,
    })
    expect(model.after[0]).toMatchObject({
      gate: 'after_previous',
      skipped: true,
      series_group_id: 'jsa',
      series_name: 'JSA',
      volume_year: 2010,
      comicvineIssueId: '4051-1',
      comicvineSeriesId: '4051',
      saved: true,
      defaultIncluded: true,
    })
  })

  it('tolerates malformed optional identity fields and resolves after rows by position', () => {
    const model = buildReplacementModel(previewFixture({
      before: [
        {
          issue_id: 26360, position: 0, series_name: 'Starman', issue_number: '55',
          gate: 'unknown', skipped: false, saved: true,
        },
        {
          issue_id: 777, position: 1, series_name: 'Starman', issue_number: '55',
          gate: 'after_previous', skipped: false, saved: true,
        },
      ],
      after: [
        {
          issue_id: 777, position: 0, series_name: 'Starman', issue_number: '55',
          gate: 'none', skipped: false, saved: true, manual: false,
        },
        {
          issue_id: 999, position: 3, series_name: 'Unknown', issue_number: '1',
          gate: 'none', skipped: false, saved: false, manual: true,
        },
      ],
      adoption_entries: [
        {
          cbl_position: 0, cbl_entry_id: 1, series_name: 'Starman', issue_number: '55',
          series_group_id: 'starman', comicvine_issue_id: 4050, comicvine_series_id: 4050,
          resolved_issue_id: '26360', volume_year: '2001', publication_year: '2002',
          adopted: 'yes',
        },
      ],
    }))

    expect(model.adoptionByIssue.size).toBe(0)
    expect(model.adoptionByIssue).toEqual(new Map())
    expect(model.before[0].gate).toBe('none')
    expect(model.before[0].comicvineIssueId).toBeNull()
    // Position fallback preserves identity for a row without a resolved issue id.
    expect(model.after[0]).toMatchObject({
      series_group_id: 'starman',
      volume_year: null,
      comicvineIssueId: null,
      defaultIncluded: true,
      saved: true,
    })
    // A manual row with no adoption row stays visible but carries no source identity.
    expect(model.after[1]).toMatchObject({
      series_group_id: undefined,
      series_name: undefined,
      volume_year: null,
      defaultIncluded: false,
      saved: false,
      manual: true,
    })
  })

  it('restores saved volume and entry choices from the source-linked Add/Update flow', () => {
    const preview = previewFixture({
      before: [
        {
          issue_id: 26360, position: 0, series_name: 'Starman', issue_number: '55',
          gate: 'none', skipped: false, saved: true, manual: false,
        },
      ],
      after: [
        {
          issue_id: 26360, position: 0, series_name: 'Starman', issue_number: '55',
          gate: 'none', skipped: false, saved: true, manual: false,
        },
        {
          issue_id: 30002, position: 1, series_name: 'JSA', issue_number: '1',
          gate: 'none', skipped: false, saved: true, manual: false,
        },
        {
          issue_id: 30003, position: 2, series_name: 'JSA', issue_number: '2',
          gate: 'none', skipped: false, saved: true, manual: false,
        },
      ],
      adoption_entries: [
        {
          cbl_position: 0, cbl_entry_id: 1, series_name: 'Starman', issue_number: '55',
          series_group_id: 'starman', resolved_issue_id: 26360, adopted: true,
        },
        {
          cbl_position: 1, cbl_entry_id: 2, series_name: 'JSA', issue_number: '1',
          series_group_id: 'jsa', resolved_issue_id: 30002, adopted: true,
        },
        {
          cbl_position: 2, cbl_entry_id: 3, series_name: 'JSA', issue_number: '2',
          series_group_id: 'jsa', resolved_issue_id: 30003, adopted: true,
        },
      ],
    })
    const model = buildReplacementModel(preview, {
      // A whole volume was excluded in #4023; one issue inside it was explicitly
      // re-included, which must win over the position-level decision.
      series_overrides: { 1: false, 2: false },
      entry_decisions: { 2: true },
    })

    expect(model.after.map((entry) => [entry.comicId, entry.included])).toEqual([
      [26360, true],
      [30002, true],
      [30003, false],
    ])
    expect(model.adoptionByPosition.get(2)?.cbl_entry_id).toBe(3)
  })
})

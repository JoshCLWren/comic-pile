import { describe, expect, it } from 'vitest'
import { buildReplacementModel } from '../utils/readingListReplacementModel'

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
})

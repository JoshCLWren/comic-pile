import { describe, expect, it } from 'vitest'
import {
  applyCblAdoptionChoices,
  buildCblSeriesGroups,
  cblEntryCheckboxLabel,
  cblSeriesGroupLabel,
} from '../utils/cblAdoptionPlan'
import type { CBLAdoptionPreview, CBLAdoptionPreviewEntry } from '../services/api-cbl-sources'

function entry(overrides: Partial<CBLAdoptionPreviewEntry>): CBLAdoptionPreviewEntry {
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

const preview: CBLAdoptionPreview = {
  source: {
    source_list_id: 7,
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    source_path: 'Ultimate.cbl',
    content_hash: 'hash-1',
    revision_sha: 'abcdef1234567890',
  },
  total_positions: 2,
  entries: [
    entry({}),
    entry({
      cbl_position: 2,
      cbl_entry_id: 102,
      issue_number: '2',
      adoption_class: 'missing_importable',
      adoption_decision: 'would_create_missing',
      resolved_issue_id: null,
      canonical_issue_id: null,
      resolution_status: 'no_owned_issue_for_comicvine_id',
    }),
  ],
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
  },
}

describe('applyCblAdoptionChoices', () => {
  it('excludes a series locally without changing the original preview', () => {
    const next = applyCblAdoptionChoices(preview, { 'group-1': false }, {})
    expect(next.summary.final_adopted_count).toBe(0)
    expect(next.summary.excluded_count).toBe(2)
    expect(next.entries.every((item) => item.adoption_decision === 'excluded')).toBe(true)
    expect(preview.summary.final_adopted_count).toBe(2)
  })

  it('lets an entry decision override a series exclude', () => {
    const next = applyCblAdoptionChoices(preview, { 'group-1': false }, { '101': true })
    expect(next.entries[0]?.adopted).toBe(true)
    expect(next.entries[1]?.adopted).toBe(false)
    expect(next.summary.reused_existing_count).toBe(1)
    expect(next.summary.excluded_count).toBe(1)
  })

  it('excludes one owned entry individually without dropping the missing issue', () => {
    const next = applyCblAdoptionChoices(preview, {}, { '101': false })
    expect(next.entries[0]?.adoption_decision).toBe('excluded')
    expect(next.entries[0]?.adopted).toBe(false)
    expect(next.entries[1]?.adopted).toBe(true)
    expect(next.summary.reused_existing_count).toBe(0)
    expect(next.summary.missing_would_create_count).toBe(1)
    expect(next.summary.excluded_positions).toEqual([1])
  })

  it('lets an unresolved entry be skipped without guessing identity', () => {
    const unresolvedPreview: CBLAdoptionPreview = {
      ...preview,
      entries: [
        entry({
          adoption_class: 'ambiguous_unresolved',
          adoption_decision: 'unresolved',
          adopted: false,
          resolved_issue_id: null,
          canonical_issue_id: null,
        }),
      ],
    }
    const skipped = applyCblAdoptionChoices(unresolvedPreview, {}, { '101': false })
    expect(skipped.entries[0]?.adoption_decision).toBe('excluded')
    expect(skipped.summary.excluded_positions).toEqual([1])
    const left = applyCblAdoptionChoices(unresolvedPreview, {}, {})
    expect(left.entries[0]?.adoption_decision).toBe('unresolved')
    expect(left.summary.unresolved_positions).toEqual([1])
  })

  it('treats missing issues with no explicit choice as awaiting opt-in', () => {
    const awaitingPreview: CBLAdoptionPreview = {
      ...preview,
      entries: [
        entry({
          cbl_entry_id: 102,
          adoption_class: 'missing_importable',
          adoption_decision: 'awaiting_opt_in',
          adopted: false,
          resolved_issue_id: null,
          canonical_issue_id: null,
        }),
      ],
    }
    const next = applyCblAdoptionChoices(awaitingPreview, {}, {})
    expect(next.entries[0]?.adoption_decision).toBe('would_create_missing')
    const none = applyCblAdoptionChoices(
      {
        ...awaitingPreview,
        entries: [
          entry({
            cbl_entry_id: 102,
            adoption_class: 'missing_importable',
            adoption_decision: 'awaiting_opt_in',
            adopted: false,
            resolved_issue_id: null,
            canonical_issue_id: null,
          }),
        ],
      },
      { 'group-1': false },
      {},
    )
    expect(none.entries[0]?.adoption_decision).toBe('excluded')
  })
})

it('keeps collection exclusions out even when both include choices are true', () => {
  const blocked = entry({ collection_excluded: true, collection_exclusion_reason: 'collection_volume_excluded' })
  const next = applyCblAdoptionChoices({ ...preview, entries: [blocked] }, { [blocked.series_group_id]: true }, { [String(blocked.cbl_entry_id)]: true })
  expect(next.entries[0]?.adopted).toBe(false)
  expect(next.entries[0]?.adoption_decision).toBe('excluded')
  expect(next.summary.final_adopted_count).toBe(0)
})

it('keeps uncertain volume identity unresolved despite an Include choice', () => {
  const blocked = entry({ collection_excluded: true, collection_exclusion_reason: 'collection_identity_requires_review' })
  const next = applyCblAdoptionChoices({ ...preview, entries: [blocked] }, {}, { [String(blocked.cbl_entry_id)]: true })
  expect(next.entries[0]?.adoption_decision).toBe('unresolved')
  expect(next.summary.unresolved_count).toBe(1)
})

it('excludes a series with ambiguous_unresolved entries via series decision', () => {
  const unresolvedPreview: CBLAdoptionPreview = {
    ...preview,
    entries: [
      entry({
        cbl_entry_id: 101,
        cbl_position: 1,
        adoption_class: 'ambiguous_unresolved',
        adoption_decision: 'unresolved',
        adopted: false,
        resolved_issue_id: null,
        canonical_issue_id: null,
      }),
      entry({
        cbl_entry_id: 102,
        cbl_position: 2,
        adoption_class: 'ambiguous_unresolved',
        adoption_decision: 'unresolved',
        adopted: false,
        resolved_issue_id: null,
        canonical_issue_id: null,
      }),
    ],
  }
  const next = applyCblAdoptionChoices(unresolvedPreview, { 'group-1': false }, {})
  expect(next.entries[0]?.adoption_decision).toBe('excluded')
  expect(next.entries[1]?.adoption_decision).toBe('excluded')
  expect(next.summary.excluded_count).toBe(2)
  expect(next.summary.unresolved_count).toBe(0)
})

it('lets an entry choice override a series exclude for an unresolved entry', () => {
  const unresolvedPreview: CBLAdoptionPreview = {
    ...preview,
    entries: [
      entry({
        cbl_entry_id: 101,
        adoption_class: 'ambiguous_unresolved',
        adoption_decision: 'unresolved',
        adopted: false,
        resolved_issue_id: null,
        canonical_issue_id: null,
      }),
    ],
  }
  const excluded = applyCblAdoptionChoices(unresolvedPreview, { 'group-1': false }, {})
  expect(excluded.entries[0]?.adoption_decision).toBe('excluded')
  expect(excluded.summary.unresolved_count).toBe(0)

  // Unskip after a series exclude returns the entry to needs-attention.
  const reconsidered = applyCblAdoptionChoices(
    unresolvedPreview,
    { 'group-1': false },
    { '101': true },
  )
  expect(reconsidered.entries[0]?.adoption_decision).toBe('unresolved')
  expect(reconsidered.summary.unresolved_count).toBe(1)
})

describe('buildCblSeriesGroups', () => {
  it('groups the source by Comic Vine volume and keeps source order', () => {
    const groups = buildCblSeriesGroups({
      ...preview,
      entries: [
        entry({ cbl_position: 1, cbl_entry_id: 101, series_group_id: 'volume-a' }),
        entry({
          cbl_position: 2,
          cbl_entry_id: 102,
          series_group_id: 'volume-b',
          series_name: 'Ultimate Spider-Man',
          volume_year: 2019,
        }),
        entry({
          cbl_position: 3,
          cbl_entry_id: 103,
          series_group_id: 'volume-a',
          issue_number: '3',
        }),
      ],
    })

    expect(groups.map((group) => group.id)).toEqual(['volume-a', 'volume-b'])
    expect(groups[0]?.entries).toHaveLength(2)
    expect(groups[1]?.entries).toHaveLength(1)
    expect(groups[0]?.label).toBe('Ultimate Spider-Man')
    expect(groups[1]?.label).toBe('Ultimate Spider-Man (2019)')
  })

  it('reports a fully selected volume as checked', () => {
    const groups = buildCblSeriesGroups(preview)
    expect(groups).toHaveLength(1)
    expect(groups[0]?.state).toBe('checked')
    expect(groups[0]?.selectedCount).toBe(2)
    expect(groups[0]?.selectableEntries).toHaveLength(2)
  })

  it('reports a partly selected volume as indeterminate', () => {
    const next = applyCblAdoptionChoices(preview, {}, { '102': false })
    const groups = buildCblSeriesGroups(next)
    expect(groups[0]?.state).toBe('indeterminate')
    expect(groups[0]?.selectedCount).toBe(1)
  })

  it('reports a fully excluded volume as unchecked', () => {
    const next = applyCblAdoptionChoices(preview, { 'group-1': false }, {})
    const groups = buildCblSeriesGroups(next)
    expect(groups[0]?.state).toBe('unchecked')
    expect(groups[0]?.selectedCount).toBe(0)
  })

  it('keeps a volume whose issues all need resolution out of the counts', () => {
    const unresolvedPreview: CBLAdoptionPreview = {
      ...preview,
      entries: [
        entry({
          adoption_class: 'ambiguous_unresolved',
          adoption_decision: 'unresolved',
          adopted: false,
          resolved_issue_id: null,
          canonical_issue_id: null,
        }),
      ],
    }
    const groups = buildCblSeriesGroups(unresolvedPreview)
    expect(groups[0]?.selectableEntries).toHaveLength(0)
    expect(groups[0]?.selectedCount).toBe(0)
    expect(groups[0]?.state).toBe('checked')
  })

  it('labels issue checkboxes with the volume so same-named runs stay distinct', () => {
    const groups = buildCblSeriesGroups({
      ...preview,
      entries: [
        entry({ cbl_position: 1, cbl_entry_id: 101, series_group_id: 'volume-a', volume_year: 2012 }),
        entry({
          cbl_position: 2,
          cbl_entry_id: 102,
          series_group_id: 'volume-b',
          volume_year: 2019,
        }),
      ],
    })
    expect(cblEntryCheckboxLabel(groups[0]!, groups[0]!.entries[0]!)).toBe(
      'Include Ultimate Spider-Man (2012) #1',
    )
    expect(cblEntryCheckboxLabel(groups[1]!, groups[1]!.entries[0]!)).toBe(
      'Include Ultimate Spider-Man (2019) #1',
    )
  })

  it('falls back to the bare series name when no year is known', () => {
    expect(cblSeriesGroupLabel('Saga', null)).toBe('Saga')
    expect(cblSeriesGroupLabel('Saga', 2012)).toBe('Saga (2012)')
  })

  it('keeps same-named volumes distinct by their volume id', () => {
    const groups = buildCblSeriesGroups({
      ...preview,
      entries: [
        entry({
          cbl_position: 1,
          cbl_entry_id: 101,
          series_name: 'Saga',
          series_group_id: 'provider-series:comicvine:4050',
          volume_year: 2012,
        }),
        entry({
          cbl_position: 2,
          cbl_entry_id: 102,
          series_name: 'Saga',
          series_group_id: 'provider-series:comicvine:9000',
          volume_year: 2012,
        }),
      ],
    })
    expect(groups).toHaveLength(2)
    expect(groups[0]?.id).toBe('provider-series:comicvine:4050')
    expect(groups[1]?.id).toBe('provider-series:comicvine:9000')
  })

  it('becomes indeterminate when one issue of an excluded volume is rechecked', () => {
    const excluded = applyCblAdoptionChoices(preview, { 'group-1': false }, {})
    const rechecked = applyCblAdoptionChoices(excluded, { 'group-1': false }, { '101': true })
    const groups = buildCblSeriesGroups(rechecked)
    expect(groups[0]?.state).toBe('indeterminate')
    expect(groups[0]?.selectedCount).toBe(1)
  })
})

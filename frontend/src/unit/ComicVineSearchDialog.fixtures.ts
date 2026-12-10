/**
 * Sibling-series-mapping preview payload the dialog tests mock the preview hook
 * with (issue #6348). Split out of `ComicVineSearchDialog.test.tsx` so the test
 * file stays under the repository's file-size ratchet; the fixture data is
 * unchanged and still shared by every test in that file.
 */
export const siblingSeriesMappingPreviewData = {
  preview_token: 'sibling-tok',
  scope: {
    status: 'available' as const,
    scope_key: 'k',
    origin_issue_id: 1,
    series_label: 'Saga',
    basis: 'b',
  },
  provider_series: null,
  counts: {
    already_confirmed: 0,
    safe_exact_match: 0,
    needs_review_ambiguous: 0,
    needs_review_conflict: 0,
    unresolved: 0,
    excluded_special: 0,
  },
  rows: [
    {
      row_id: 'issue:1',
      issue_id: 1,
      issue_number: '1',
      title: 'Saga #1',
      classification: 'already_confirmed',
      thread_id: 10,
      thread_title: 'Saga',
      current_mapping_status: null,
      proposed_mapping: false,
      default_selected: false,
      reason: null,
    },
    {
      row_id: 'issue:2',
      issue_id: 2,
      issue_number: '2',
      title: 'Saga #2',
      classification: 'safe_exact_match',
      thread_id: 10,
      thread_title: 'Saga',
      current_mapping_status: null,
      proposed_mapping: true,
      default_selected: true,
      reason: null,
    },
  ],
  issued_at: 1,
  expires_at: null,
}
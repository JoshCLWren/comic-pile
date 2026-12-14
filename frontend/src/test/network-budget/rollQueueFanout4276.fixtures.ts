/**
 * Non-empty fixture payloads for the #4276 Roll/Queue budget spec.
 *
 * Shapes mirror the native v2 projections the real pages consume, so the
 * spec can assert rendered semantics (ordering, counts, maintenance, covers,
 * repair actions) instead of only request rows.
 */

/** The queue row fields these fixtures override; each mirrors the v2 projection field it names. */
interface QueueRowOverrides {
  queue_position?: number
  total_issues?: number
  issues_remaining?: number
  status?: 'active' | 'completed' | 'excluded'
  next_unread_issue_number?: string
  series_cover_image_url?: string
  series_metadata?: { year: number; volume: string; publisher: string }
  maintenance?: {
    unmapped_issue_count: number
    mapped_missing_cover_count: number
    missing_cover_issue_count: number
    affected_issue_count: number
    affected_issues: Array<{
      issue_id: number
      issue_number: string
      status: string
      has_confirmed_identity: boolean
      cover_image_url: string | null
    }>
    affected_issue_limit_reached: boolean
  }
  comicvine_mapping?: {
    status: string
    tracked_issue_count: number
    confirmed_issue_count: number
    needs_mapping_count: number
    needs_review_count: number
    metadata_missing_count: number
  }
  queue_exclusion_group?: { id: number; source_kind: string; source_id: number; source_name: string }
}

export const queueRow = (id: number, title: string, overrides: QueueRowOverrides = {}) => ({
  id, title, issues_remaining: 3, total_issues: 3, status: 'active', is_blocked: false,
  next_unread_issue_number: '1', queue_position: id, tags: [], series_metadata: null,
  comicvine_mapping: null, notes: null, blocking_reasons: [],
  created_at: '2026-01-01T00:00:00Z', last_activity_at: null,
  series_cover_image_url: null, ...overrides,
})

export const SAGA_QUEUE_ROW = () => queueRow(44, 'Saga', {
  queue_position: 1, total_issues: 5, next_unread_issue_number: '5',
  series_cover_image_url: 'https://covers.example.test/saga-5.jpg',
  series_metadata: { year: 2012, volume: 'Vol. 1', publisher: 'Image Comics' },
  maintenance: {
    unmapped_issue_count: 0, mapped_missing_cover_count: 1, missing_cover_issue_count: 1,
    affected_issue_count: 1,
    affected_issues: [{
      issue_id: 403, issue_number: '7', status: 'unread',
      has_confirmed_identity: true, cover_image_url: null,
    }],
    affected_issue_limit_reached: false,
  },
})

export const PAPER_GIRLS_QUEUE_ROW = () => queueRow(45, 'Paper Girls', {
  queue_position: 2,
  comicvine_mapping: {
    status: 'partial', tracked_issue_count: 3, confirmed_issue_count: 1,
    needs_mapping_count: 2, needs_review_count: 0, metadata_missing_count: 0,
  },
})

/** One cycle between the two Roll pool issues, with the server's repair option. */
export const CYCLE_GRAPH = {
  status: 'cycle',
  cycles: [{
    message: 'Reading constraint cycle: Saga #5 -> Paper Girls #1',
    edges: [{
      source: { issue_id: 401, issue_number: '5', thread_id: 44, series_title: 'Saga' },
      target: { issue_id: 402, issue_number: '1', thread_id: 45, series_title: 'Paper Girls' },
      origin: 'fixture strict order', kind: 'strict_order', list_id: 7,
      list_name: 'Fixture Reading List', prerequisite_id: null,
    }],
  }],
  cyclic_issue_ids: [401, 402],
  affected_lists: [{ list_id: 7, name: 'Fixture Reading List', mode: 'strict' }],
  affected_threads: [
    { thread_id: 44, title: 'Saga' },
    { thread_id: 45, title: 'Paper Girls' },
  ],
  repairs: [{
    action: 'delete_list', label: 'Delete Reading List "Fixture Reading List"',
    detail: 'Removes this list ordering constraints. Reading history is preserved.',
    list_id: 7, issue_id: null, prerequisite_id: null,
  }],
  unresolved_reference_count: 0,
  frontier_audit: null,
}

export const HEALTHY_GRAPH = {
  status: 'ok', cycles: [], cyclic_issue_ids: [], affected_lists: [],
  affected_threads: [], repairs: [], unresolved_reference_count: 0, frontier_audit: null,
}

export const BOUNDARIES = {
  evaluator: 'enabled',
  threads: {
    44: {
      thread_id: 44, state: 'available', summary: 'Saga #5 is ready to read',
      blockers: [],
      next: {
        issue: {
          issue_id: 401, thread_id: 44, thread_title: 'Saga', issue_number: '5',
          volume_label: null, label: 'Saga #5',
          reading_lists: [{ list_id: 7, name: 'Fixture Reading List', mode: 'strict' }],
        },
        editor: null,
      },
    },
    45: {
      thread_id: 45, state: 'blocked', summary: 'Paper Girls #1 waits for Saga #5',
      blockers: [{
        kind: 'prerequisite', origin: 'reader_prerequisite',
        reason: 'Reader prerequisite: read Saga #5 first',
        waiting_on: [{
          issue_id: 401, thread_id: 44, thread_title: 'Saga', issue_number: '5',
          volume_label: null, label: 'Saga #5',
          reading_lists: [{ list_id: 7, name: 'Fixture Reading List', mode: 'strict' }],
        }],
        editor: {
          kind: 'prerequisite', label: 'blocked prerequisite', thread_id: 44,
          issue_id: 401, prerequisite_id: 9, list_id: null,
        },
        release_date: null,
      }],
      next: null,
    },
  },
}

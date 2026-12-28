import type { RateResponsePayload } from '../types'
import type { components } from '../generated/openapi'

type IssueReadRateResponse = components['schemas']['IssueReadRateResponse']

/**
 * Adapt the native V2 issue read/rate response to the Python RateResponse shape
 * expected by the frontend. The native V2 returns IssueReadRateResponse with
 * issue and thread progress, while the Python v1 returns a flat RateResponse
 * that extends ThreadResponse with roll_reconciliation.
 */
export function adaptNativeV2Rate(native: IssueReadRateResponse): RateResponsePayload {
  const thread = native.thread
  const issue = native.issue

  // Prefer the server-authored last-read record (#7512). Only an older or
  // partial response falls back to building one from the updated card.
  const lastRead = native.last_read ?? (native.read_event_created ? {
    issue_id: issue.issue_id,
    issue_number: issue.issue_number,
    thread_id: thread.thread_id,
    thread_title: issue.thread_title,
    read_at: issue.read_at ?? new Date().toISOString(),
  } : undefined)
  const rollReconciliation = lastRead ? { last_read: lastRead } : undefined

  return {
    rated_issue_read_at: issue.read_at ?? null,
    die_after: native.die_after,
    undo_snapshot_id: native.undo_snapshot_id ?? null,
    issue: native.issue ?? null,
    die_state: native.die_state ?? null,
    pool_version: native.pool_version ?? null,
    last_read: lastRead ?? null,
    // ThreadResponse fields from native thread progress
    id: thread.thread_id,
    title: issue.thread_title,
    issues_remaining: thread.issues_remaining,
    queue_position: 0, // Not in native thread progress
    status: thread.status,
    last_rating: thread.last_rating ?? null,
    last_activity_at: null, // Not in native thread progress
    notes: null,
    is_test: false,
    is_blocked: false,
    created_at: new Date().toISOString(), // Not in native thread progress
    total_issues: undefined,
    reading_progress: thread.reading_progress ?? undefined,
    next_unread_issue_id: thread.next_unread_issue_id ?? undefined,
    next_unread_issue_number: thread.next_unread_issue_number ?? undefined,
    manual_creator_credits: [],
    blocking_reasons: [],
    roll_reconciliation: rollReconciliation,
  }
}

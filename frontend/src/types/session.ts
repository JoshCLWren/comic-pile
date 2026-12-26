/* Roll session and Snooze types (#7424). */

import type { components } from '../generated/openapi'
import type { ReadingBandwidth } from './readingMode'

export interface SessionThread {
  id: number;
  title: string;
  notes?: string | null;
  issues_remaining?: number;
  queue_position?: number;
  total_issues?: number | null;
  reading_progress?: string | null;
  issue_id?: number | null;
  issue_number?: string | null;
  /** Alternate overall/story number for the same physical comic (#4652). */
  issue_number_alias?: string | null;
  /** Provider's own issue number, only from a confirmed identity (#4652). */
  provider_issue_number?: string | null;
  next_issue_id?: number | null;
  next_issue_number?: string | null;
  last_rolled_result?: number | null;
  issues_read?: number | null;
  last_rating?: number | null;
  tags?: components['schemas']['TagResponse'][];
}

export type SnoozeCorrectionReason =
  | 'heavy_snooze_shift'
  | 'light_snooze_deflate'
  | 'confidence_degrade'
  | 'no_correction'
  | 'clarification_needed'

export interface SnoozeCorrectionInfo {
  bandwidth_changed: boolean;
  active_bandwidth: ReadingBandwidth | null;
  active_confidence: number | null;
  predicted_bandwidth: ReadingBandwidth | null;
  reason_code: SnoozeCorrectionReason;
  suggest_clarification: boolean;
}

/** Client view of the Snooze response used to decide clarification UI. */
export interface SnoozeSessionResponse {
  current_die: number;
  pending_thread_id: number | null;
  reading_mode_suggested: boolean;
  correction: SnoozeCorrectionInfo | null;
  /** Roll resources the snooze committed; absent fields mean refresh (#7513). */
  write_through?: components['schemas']['RollWriteThrough'];
}

// The session index, current-session, details and snapshot wire types were
// retired with the legacy session surface (#4839, #4343, #5886).

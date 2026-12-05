import type {
  ReadingBandwidth,
  ReadingIntent,
  RollLastReadPayload,
  SessionMode,
  SessionThread,
} from './index'
import type { Tag } from '../services/api-tags'

export type { ReadingBandwidth, ReadingIntent, SessionMode, SessionModeCorrectionGuidance } from './index'

/**
 * Why the Roll pool has no in-play faces. One minimal reason derived from the
 * already-loaded canonical eligibility inputs; never a list, count or
 * whole-library report.
 */
export type RollPoolReason =
  | 'ready'
  | 'no_series'
  | 'all_blocked'
  | 'all_completed'
  | 'all_out_of_pool'
  | 'all_filtered'

/** Whether one include tag or every include tag must match a candidate. */
export type RollTagIncludeMode = 'any' | 'all'

/**
 * The reader's persistent Roll include/exclude tag constraint (#5962).
 * `active: false` is the neutral state: no include requirement and no
 * exclusion, so every canonical Reading List frontier stays a candidate.
 */
export interface RollTagFilters {
  include_mode: RollTagIncludeMode
  include_tags: Tag[]
  exclude_tags: Tag[]
  active: boolean
}

/** Full replacement payload for the reader-owned Roll tag constraint. */
export interface UpdateRollTagFiltersPayload {
  include_mode: RollTagIncludeMode
  include_tag_ids: number[]
  exclude_tag_ids: number[]
}

/** Lightweight thread summary returned by the Roll bootstrap endpoint. */
export interface RollBootstrapThread {
  id: number
  title: string
  issue_id?: number | null
  issue_number?: string | null
  blocking_reasons?: string[]
  route_labels?: string[]
  overflow_routes_count?: number
  last_activity_at?: string | null
  /** Visible direct tags, so a die face shows tag context before rolling (#3425). */
  tags?: Tag[]
}

/** One direct continuity blocker for a pending roll. */
export interface RollRecoveryBlocker {
  rule_id: number | null
  source_type: 'issue' | 'crossover'
  source_id: number
  source_label: string
  satisfaction_type: 'item_read' | 'all_members_read' | 'checkpoint' | 'selected_members_read'
  satisfied: false
  causing_issue_ids: number[]
  causing_member_issue_ids: number[]
  note: string | null
  crossover_id?: number | null
  sequence_position?: number | null
}

/** One currently readable prerequisite recommended by continuity traversal. */
export interface RollRecoveryPrerequisite {
  node_type: 'issue' | 'crossover'
  node_id: number
  label: string
  is_readable?: boolean
}

/** One labeled step in a continuity prerequisite path. */
export interface RollRecoveryChainNode extends RollRecoveryPrerequisite {
  is_readable: boolean
}

/** A bounded traversal diagnostic that explains malformed or oversized plans. */
export interface RollRecoveryDiagnostic {
  code: 'cycle_detected' | 'depth_limit_exceeded' | 'node_limit_exceeded'
  node_type: 'issue' | 'crossover'
  node_id: number
  limit?: number | null
}

/** Recovery context that keeps the original pending roll visible while blocked. */
export interface RollRecoveryInfo {
  original_thread_id: number
  original_thread_title: string
  direct_blockers: RollRecoveryBlocker[]
  readable_prerequisites: RollRecoveryPrerequisite[]
  chains?: RollRecoveryChainNode[][]
  diagnostics?: RollRecoveryDiagnostic[]
}

/** Request for accepting one concrete issue prerequisite recommendation. */
export interface RollPrerequisiteSwitchRequest {
  node_type: 'issue'
  node_id: number
}

/** Active Roll target after accepting a prerequisite recommendation. */
export interface RollPrerequisiteSwitchResponse {
  original_thread_id: number
  target_thread_id: number
  target_thread_title: string
  target_issue_id: number
  target_issue_number: string
  changed: boolean
}

/**
 * Canonical session reading-mode snapshot returned by Roll bootstrap.
 * Raw confidence is metadata for other surfaces and must not render in compact controls.
 */
export interface SessionModeState {
  bandwidth: ReadingBandwidth | string | null
  intent: ReadingIntent | string | null
  source?: string | null
  confidence?: number | null
  version?: string | number | null
}

/** Human-readable label for a bandwidth or intent value; falls back to the raw value. */
export function readingModeLabel(value: string | null | undefined): string {
  if (!value) return ''
  const normalized = value.trim().toLowerCase()
  if (normalized === 'balanced') return 'Balanced'
  if (normalized === 'light') return 'Light'
  if (normalized === 'deep') return 'Deep'
  if (normalized === 'momentum') return 'Momentum'
  if (normalized === 'familiar') return 'Familiar'
  if (normalized === 'explore') return 'Explore'
  if (normalized === 'random') return 'Random'
  return value.trim()
}

/** Compact `Bandwidth · Intent` summary for header-scale mode controls. */
export function formatSessionMode(mode: SessionModeState | null | undefined): string {
  if (!mode) return ''
  const parts = [readingModeLabel(mode.bandwidth), readingModeLabel(mode.intent)].filter(Boolean)
  return parts.join(' · ')
}

/** Bounded bootstrap payload for the Roll initial render. */
export interface RollBootstrapResponse {
  session_id: number
  user_id: number
  pending_thread_id: number | null
  last_rolled_result: number | null
  session_mode: SessionMode
  active_thread: SessionThread | null
  roll_recovery?: RollRecoveryInfo | null
  roll_pool: RollBootstrapThread[]
  snoozed_threads: RollBootstrapThread[]
  snoozed_count: number
  /** Complete, uncapped snoozed series ids; `snoozed_threads` is a 20-row display summary. */
  snoozed_thread_ids?: number[]
  /** Minimal empty-pool explanation; absent only for legacy fixtures. */
  pool_reason?: RollPoolReason
  timezone?: string | null
  /**
   * Session last-read projection (#2720). The retained v1 bootstrap does not
   * send it, so the field stays optional; the dedicated `roll.lastRead` cache
   * seeded by a rate response is the authoritative client-side fallback.
   */
  last_read?: RollLastReadPayload | null
}
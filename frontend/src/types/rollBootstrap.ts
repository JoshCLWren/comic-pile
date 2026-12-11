import type {
  RollLastReadPayload,
  SessionThread,
} from './index'
import type { Tag } from '../services/api-tags'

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
  | 'all_filtered_out'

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
 * Authoritative pending series id carried by one Bootstrap payload.
 *
 * The server still owns this pointer until #4340/#4299 retire the Bootstrap
 * route, so the two consumers that genuinely need server truth — ambiguity
 * recovery in `hooks/rollMutationReconciliation.ts` (#6497 rewrites them onto
 * scoped resources) — read it through this accessor instead of naming the wire
 * field. Rendering surfaces never call it: the browser-owned pending selection
 * (#6493) is their pending source, and the Queue reads that store (#6494).
 *
 * Keeping the field access in this module is what lets the rest of the client
 * migrate off the server pointer one issue at a time.
 *
 * @param state - One adapted Bootstrap payload, or nothing while it settles.
 * @returns The normalized pending series id, or null when none is pending.
 */
export function rollBootstrapPendingThreadId(
  state: RollBootstrapResponse | null | undefined,
): number | null {
  const value = state?.pending_thread_id
  if (value === null || value === undefined) return null
  const normalized = Number(value)
  return Number.isFinite(normalized) ? normalized : null
}

/**
 * Session id that owns the undo snapshots of the latest rating (#3194).
 *
 * `session_id` is no longer a Roll UI field (#6497); the native payload still
 * carries it until #6498 deletes Bootstrap, so undo reads it through this one
 * runtime-checked accessor instead of widening the response type.
 */
export function rollBootstrapUndoSessionId(
  state: RollBootstrapResponse | null | undefined,
): number | null {
  if (!state) return null
  const value: unknown = Reflect.get(state, 'session_id')
  return typeof value === 'number' && Number.isInteger(value) ? value : null
}

/** Bounded bootstrap payload for the Roll initial render. */
export interface RollBootstrapResponse {
  user_id: number
  pending_thread_id: number | null
  last_rolled_result: number | null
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
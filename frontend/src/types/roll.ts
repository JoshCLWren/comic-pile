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

/** Lightweight thread summary rendered by the Roll pool and die faces. */
export interface RollPoolThread {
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

/** Face sequence recorded by the authoritative Roll offer (#6791). */
export interface RollFaceSequence {
  /**
   * One-based physical faces the die landed on, in order, as recorded by the
   * authoritative offer. Absent only from pre-sequence callers; the
   * automatic Roll Again reroll it names never issues another offer.
   */
  face_landings?: number[]
  /** One-based physical face that resolved this offer. */
  resolving_face?: number
  /** One-based direct comic face of the final comic; equals `result`. */
  direct_face?: number
}

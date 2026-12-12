import type {
  RollLastReadPayload,
  SessionThread,
} from './index'
import type { RollPoolReason, RollPoolThread, RollRecoveryInfo } from './roll'

/**
 * Authoritative pending series id carried by one Bootstrap payload.
 *
 * The server still owns this pointer until #4340/#4299 retire the Bootstrap
 * route, so the two consumers that genuinely need server truth read it through
 * this accessor instead of naming the wire field. Rendering surfaces never call
 * it: the browser-owned pending selection (#6493) is their pending source.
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

/** Bounded bootstrap payload for the Roll initial render. */
export interface RollBootstrapResponse {
  user_id: number
  /**
   * Owner of the latest rating's undo snapshots (#3194). Not a Roll UI or
   * reading-session field (#6497); only rating Undo reads it, until #6498.
   */
  session_id?: number
  pending_thread_id: number | null
  last_rolled_result: number | null
  active_thread: SessionThread | null
  roll_recovery?: RollRecoveryInfo | null
  roll_pool: RollPoolThread[]
  snoozed_threads: RollPoolThread[]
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

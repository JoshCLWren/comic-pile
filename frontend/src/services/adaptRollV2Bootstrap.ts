import type { RollBootstrapResponse, RollPoolReason } from '../types/rollBootstrap'
import type { RollV2BootstrapResponse } from '../types/rollV2'

const POOL_REASONS: readonly RollPoolReason[] = [
  'ready',
  'no_series',
  'all_blocked',
  'all_completed',
  'all_out_of_pool',
]

function isPoolReason(value: unknown): value is RollPoolReason {
  return POOL_REASONS.some((reason) => reason === value)
}

/**
 * Read the server pending pointer from a retained Roll Bootstrap payload.
 *
 * Ambiguous-mutation recovery is the only reader: every UI consumer reads the
 * browser-owned pending selection instead (#6493/#6494), and #6497 replaces the
 * reconciliation path that still compares this server value. Keeping the field
 * access in the adapter that #6498 deletes leaves the retired pointer out of
 * hooks and pages.
 *
 * @param bootstrap - Retained Roll Bootstrap payload, if any.
 * @returns Normalized pending thread id, or null when absent or malformed.
 */
export function bootstrapPendingThreadId(
  bootstrap: Pick<RollBootstrapResponse, 'pending_thread_id'> | null | undefined,
): number | null {
  const value = bootstrap?.pending_thread_id
  if (value === null || value === undefined) return null
  const normalized = Number(value)
  return Number.isFinite(normalized) ? normalized : null
}

/**
 * Preserve the established Roll view state while using v2's canonical
 * issue-level candidate projection. Visible die-face tags come directly
 * from native Rust; retired exclusion reports are not required.
 */
export function adaptRollV2Bootstrap(state: RollV2BootstrapResponse): RollBootstrapResponse {
  if (!Array.isArray(state.rollable) || !isPoolReason(state.pool_reason)) {
    throw new Error('Incomplete native Roll v2 bootstrap response')
  }

  return {
    ...state,
    roll_pool: state.rollable.map(({ thread, issue, routes, overflow_routes_count }) => {
      if (!Array.isArray(thread.tags) || !issue || !Array.isArray(routes)) {
        throw new Error('Incomplete native Roll v2 candidate')
      }
      if (!Number.isInteger(overflow_routes_count) || overflow_routes_count < 0) {
        throw new Error('Incomplete native Roll v2 candidate')
      }
      return {
        ...thread,
        issue_id: issue.id,
        issue_number: issue.number,
        route_labels: routes.map((route) => route.name),
        overflow_routes_count,
      }
    }),
  }
}

import type { RollBootstrapResponse } from '../types/rollBootstrap'
import type { RollPoolReason } from '../types/roll'
import type { RollV2BootstrapResponse } from '../types/rollV2'

const POOL_REASONS: readonly RollPoolReason[] = [
  'ready',
  'no_series',
  'all_blocked',
  'all_completed',
  'all_out_of_pool',
  'all_filtered_out',
]

function isPoolReason(value: unknown): value is RollPoolReason {
  return POOL_REASONS.some((reason) => reason === value)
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

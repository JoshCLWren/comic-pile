import type { EligibleIssueIdsResponse } from '../../services/rollResourcesApi'

/** Compact Reading List health reported by the eligible-pool projection. */
export type RollGraphStatus = EligibleIssueIdsResponse['graph_status']

/**
 * Whether Roll should mount the detailed reading-graph diagnostic read.
 *
 * Roll's eligible-pool projection already evaluated the same canonical
 * snapshot, so a healthy status must never trigger the audit-heavy
 * `/v2/reading-graph` read. A cycle or an invalid reference is a real problem
 * even when the die still has eligible candidates, so those statuses enable
 * the repair card.
 *
 * An unavailable status is never treated as healthy: a failed compact read
 * falls back to the detailed diagnostic once, while a pending read stays
 * disabled until the status actually arrives. A settled response that omits
 * the status also falls back, and unknown runtime values fail closed the same
 * way a non-`ok` status does.
 *
 * @param input - Latest eligible-pool status, whether data settled and
 *   whether that read failed.
 * @returns True when the detailed graph read is required.
 */
export function shouldReadRollGraphDiagnostics(input: {
  status: RollGraphStatus | undefined
  isError: boolean
  hasData?: boolean
}): boolean {
  if (input.isError) return true
  if (input.status == null) return input.hasData === true
  return input.status !== 'ok'
}

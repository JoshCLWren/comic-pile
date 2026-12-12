import { ReadingGraphProblemCard } from '../../../components/ReadingGraphProblemCard'
import type { EligibleIssueIdsResponse } from '../../../services/rollResourcesApi'
import { shouldReadRollGraphDiagnostics } from '../rollGraphDiagnostics'

/**
 * Roll's mount of the shared graph recovery card.
 *
 * The eligible-pool projection already carries authoritative graph health, so
 * Roll withholds the audit-heavy detailed read until a real problem (or an
 * unavailable status) makes it necessary. Other screens keep mounting
 * `ReadingGraphProblemCard` directly with its default always-on read.
 */
export function RollGraphProblemCard({
  eligible,
}: {
  eligible: { data?: EligibleIssueIdsResponse; isError: boolean }
}) {
  const enabled = shouldReadRollGraphDiagnostics({
    status: eligible.data?.graph_status,
    isError: eligible.isError,
    hasData: eligible.data != null,
  })
  return <ReadingGraphProblemCard enabled={enabled} />
}

import { useIssueAffinity } from '../../../hooks/useIssueAffinity'
import type { IssueAffinityResponse } from '../../../services/api-issues'

function stars(value: number): string {
  return (Math.min(10, Math.max(1, Math.round(value * 2))) / 2).toFixed(1)
}

function provenance(data: IssueAffinityResponse): string {
  if (data.model === 'personal_mean') {
    return `Based on your rating average · ${data.history_rows} rated comics`
  }
  const categories = new Set(data.contributions
    .filter(({ contribution }) => contribution !== 0)
    .map(({ namespace }) => namespace.replace(/^creator:/, '')))
  return [`${data.matching_evidence_issues} matching rated comics`, ...categories].join(' · ')
}

export function IssueAffinityPanel({ issueId }: { issueId: number }) {
  const { data, isPending, isError } = useIssueAffinity(issueId)
  // The response always carries a numeric estimate for an owned target;
  // insufficient evidence is the explicit 3.5 default.
  const estimate = data?.estimate ?? null
  const dataSupported = data?.status === 'ready'
  const summary = dataSupported && data ? provenance(data) : 'Default estimate'
  const averageHint =
    dataSupported && data && data.model !== 'personal_mean' && data.personal_mean != null
      ? ` · your average ${stars(data.personal_mean)}`
      : ''
  return (
    <div
      role="status"
      data-testid="issue-affinity-panel"
      className="min-w-0 text-sm text-[var(--theme-text-muted)] [overflow-wrap:anywhere]"
    >
      Predicted rating:{' '}
      {isPending ? 'Loading…' : isError || !data || data.issue_id !== issueId ? 'Unavailable' : (
        <>
          <strong className="whitespace-nowrap text-[var(--theme-personal-accent)]">
            {estimate != null ? stars(estimate) : '3.5'} / 5
          </strong>
          <span className="block text-xs">
            {summary}
            {averageHint}
          </span>
        </>
      )}
    </div>
  )
}

export default IssueAffinityPanel

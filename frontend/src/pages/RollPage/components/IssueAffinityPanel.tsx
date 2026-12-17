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
  // Round displayed estimate and displayed personal baseline to nearest 0.5
  // in legal range 0.5–5.0, deterministic half-up ties.
  // 3.24→3.0, 3.25→3.5, 3.74→3.5, 3.75→4.0, 4.82→5.0.
  // Consistent one decimal place.
  const roundHalf = (value: number) => {
    return (Math.round(value * 2) / 2).toFixed(1)
  }
  const estimate = data?.estimate != null ? roundHalf(data.estimate) : '3.5'
  const personalMean = data?.personal_mean != null ? roundHalf(data.personal_mean) : null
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

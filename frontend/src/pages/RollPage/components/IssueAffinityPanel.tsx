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

/**
 * The prediction line itself, shared by the standalone panel and the rating
 * area it is folded into (#7751). Loading, failure and the explicit default
 * stay distinct; it never fabricates an estimate.
 */
export function AffinityEstimate({
  data,
  isPending,
  isError,
}: {
  data?: IssueAffinityResponse
  isPending: boolean
  isError: boolean
}) {
  // The response always carries a numeric estimate for an owned target;
  // insufficient evidence is the explicit 3.5 default.
  const estimate = data?.status === 'ready' ? data.estimate : null
  const dataSupported = estimate != null
  const summary = dataSupported && data ? provenance(data) : 'Default estimate'
  const averageHint =
    dataSupported && data && data.model !== 'personal_mean' && data.personal_mean != null
      ? ` · your average ${stars(data.personal_mean)}`
      : ''
  return (
    <div
      role="status"
      data-testid="issue-affinity-panel"
      className="min-h-9 min-w-0 text-sm text-[var(--theme-text-muted)] [overflow-wrap:anywhere]"
    >
      Predicted rating:{' '}
      {isPending ? (
        <>
          Loading…
          {/* #7545: reserve the provenance line's slot while the prediction
              read is in flight, so its arrival cannot push the rating
              slider down. One text-xs line (h-4) matches the loaded
              two-line estimate at its minimum height. */}
          <span className="block text-xs" aria-hidden="true" data-testid="issue-affinity-skeleton">
            <span className="block h-4 w-40 max-w-full rounded bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />
          </span>
        </>
      ) : isError || !data ? 'Unavailable' : (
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

export function IssueAffinityPanel({ issueId, rollPending = false }: { issueId: number; rollPending?: boolean }) {
  const { data: result, isPending, isError } = useIssueAffinity(issueId, { rollPending })
  // The server resolves an owned suppressed duplicate to its canonical ID.
  // Match this result to the selection that requested it, not to the returned ID.
  const data = result?.requestedIssueId === issueId ? result.prediction : undefined
  return <AffinityEstimate data={data} isPending={isPending} isError={isError} />
}

export default IssueAffinityPanel

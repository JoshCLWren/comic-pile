import { useState } from 'react'
import axios from 'axios'

import { useIssueAffinity } from '../../../hooks/useIssueAffinity'
import type { IssueAffinityResponse } from '../../../services/api-issues'

/** Namespace shown to readers: creator roles drop their prefix. */
function namespaceLabel(namespace: string): string {
  return namespace.startsWith('creator:') ? namespace.slice('creator:'.length) : namespace
}

function contributionLabel(contribution: IssueAffinityResponse['contributions'][number]): string {
  const role = namespaceLabel(contribution.namespace)
  return contribution.display_label ? `${contribution.display_label} · ${role}` : role
}

function formatSigned(value: number): string {
  const formatted = value.toFixed(2)
  return value > 0 ? `+${formatted}` : formatted
}

/** Largest absolute contributions first; label breaks ties deterministically. */
function sortedContributions(response: IssueAffinityResponse) {
  return [...response.contributions].sort((a, b) => {
    const byMagnitude = Math.abs(b.contribution) - Math.abs(a.contribution)
    return byMagnitude !== 0 ? byMagnitude : contributionLabel(a).localeCompare(contributionLabel(b))
  })
}

function evidenceLine(response: IssueAffinityResponse): string {
  const based = `Based on ${response.matching_evidence_issues} rated comics`
  if (response.target_feature_count === 0) return based
  const matched =
    response.coverage >= 1
      ? 'all credits matched'
      : `${response.known_feature_count} of ${response.target_feature_count} credits matched`
  return `${based} · ${matched}`
}

export function IssueAffinityPanel({ issueId }: { issueId: number }) {
  // Lazy by design: the estimate query fires only after the reader
  // expands the panel, never on identity-surface mount (#7062 repair).
  const [expanded, setExpanded] = useState(false)
  const { data, isPending, isError, error, refetch } = useIssueAffinity(issueId, expanded)

  return (
    <section
      aria-label="Your estimated rating"
      data-testid="issue-affinity-panel"
      className="surface-panel space-y-2 rounded-xl p-3"
    >
      <div className="flex items-center justify-between gap-2">
        <h3 className="text-sm font-semibold text-[var(--theme-text-muted)]">Your estimated rating</h3>
        <button
          type="button"
          aria-expanded={expanded}
          onClick={() => setExpanded((value) => !value)}
          className="min-h-11 shrink-0 rounded-lg px-3 font-bold text-[var(--theme-primary-action)] hover:underline focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
        >
          {expanded ? 'Hide estimate' : 'Show estimate'}
        </button>
      </div>
      {expanded && isPending && (
        <p role="status" className="text-sm text-[var(--theme-text-muted)]">
          Loading your estimate…
        </p>
      )}
      {expanded && isError && axios.isAxiosError(error) && error.response?.status === 422 && (
        <p role="alert" className="text-sm text-[var(--theme-error)]">
          Your rated history is too large for an estimate right now.
        </p>
      )}
      {expanded && isError && !(axios.isAxiosError(error) && error.response?.status === 422) && (
        <div role="alert" className="space-y-2 text-sm">
          <p className="text-[var(--theme-error)]">Could not load your estimate.</p>
          <button
            type="button"
            onClick={() => void refetch()}
            className="min-h-11 rounded-lg px-3 font-bold text-[var(--theme-primary-action)] hover:underline focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
          >
            Retry estimate
          </button>
        </div>
      )}
      {expanded && data?.status === 'insufficient_history' && (
        <div className="space-y-1">
          <p className="text-sm text-[var(--theme-text-primary)]">
            Not enough rated comics yet for an estimate.
          </p>
          <p className="text-[11px] text-[var(--theme-text-muted)]">
            Rate a few comics and an estimate for this issue will appear here.
          </p>
        </div>
      )}
      {expanded && data?.status === 'insufficient_evidence' && (
        <div className="space-y-1">
          <p className="text-sm text-[var(--theme-text-primary)]">
            Not enough matching rated comics for this issue yet.
          </p>
          <p className="text-[11px] text-[var(--theme-text-muted)]">{evidenceLine(data)}</p>
        </div>
      )}
      {expanded && data?.status === 'ready' && data.estimate != null && (
        <div className="space-y-2">
          <p className="flex flex-wrap items-baseline gap-x-2">
            <span className="text-2xl font-black text-[var(--theme-personal-accent)]">
              {data.estimate.toFixed(1)}
            </span>
            <span className="text-xs text-[var(--theme-text-muted)]">
              estimate
              {data.personal_mean != null && ` · your average ${data.personal_mean.toFixed(1)}`}
            </span>
          </p>
          {data.contributions.length > 0 && (
            <ul className="space-y-1">
              {sortedContributions(data).map((contribution) => (
                <li
                  key={`${contribution.namespace}:${contribution.stable_id}`}
                  className="flex items-baseline justify-between gap-2 text-xs"
                >
                  <span className="min-w-0 truncate text-[var(--theme-text-primary)]">
                    {contributionLabel(contribution)}
                  </span>
                  <span className="shrink-0 text-[var(--theme-text-muted)]">
                    {formatSigned(contribution.contribution)}
                  </span>
                </li>
              ))}
            </ul>
          )}
          <p className="text-[11px] text-[var(--theme-text-muted)]">{evidenceLine(data)}</p>
          <p className="text-[11px] text-[var(--theme-text-dim)]">Estimate only — not your rating.</p>
        </div>
      )}
    </section>
  )
}

export default IssueAffinityPanel

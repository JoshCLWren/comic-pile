import { useState } from 'react'
import ComicIssueMappingAction from '../../components/ComicIssueMappingAction'
import { comicVineApi, type MetadataRefreshResponse } from '../../services/api-comicvine'
import { queryClient } from '../../query/queryClient'
import { invalidateAfterCoverRefresh } from '../../query/coverRefreshEffects'
import type { ThreadMaintenanceIssue, ThreadMaintenanceSummary } from '../../types'

interface QueueMaintenanceIssuesProps {
  threadTitle: string
  maintenance: ThreadMaintenanceSummary
}

type RefreshState = {
  status: 'idle' | 'pending' | 'success' | 'error'
  message?: string
  /** False when the outcome is terminal and another retry cannot help. */
  retryable?: boolean
}

/** Outcome-specific guidance for one explicit cover refresh. */
interface RefreshDescription {
  message: string
  retryable: boolean
}

/** Distinguish a completed refresh / absent provider art from a retryable failure. */
function describeRefresh(result: MetadataRefreshResponse): RefreshDescription {
  switch (result.outcome) {
    case 'complete':
      return {
        message: result.refreshed
          ? 'ComicVine metadata refreshed. If this issue still shows no art, the provider has no usable cover and retrying will not add one.'
          : 'ComicVine metadata was already current; no new cover was added.',
        retryable: false,
      }
    case 'no_credits':
      return {
        message:
          'ComicVine listed no creator credits for this issue. This does not tell us whether a cover exists; remap or inspect the issue before retrying.',
        retryable: false,
      }
    case 'not_confirmed':
      return {
        message:
          'This issue no longer has a confirmed ComicVine identity. Remap it instead of retrying the cover.',
        retryable: false,
      }
    case 'provider_not_configured':
      return {
        message: 'ComicVine is not configured here, so a cover retry cannot succeed.',
        retryable: false,
      }
    case 'rate_limited':
      return {
        message: result.retry_after_seconds
          ? `ComicVine asked us to wait ${result.retry_after_seconds}s before retrying.`
          : 'ComicVine asked us to wait before retrying.',
        retryable: true,
      }
    case 'timeout':
      return {
        message: 'ComicVine timed out before answering. You can retry later.',
        retryable: true,
      }
    case 'provider_unavailable':
      return {
        message: 'ComicVine is unavailable right now. You can retry later.',
        retryable: true,
      }
    case 'invalid_response':
      return {
        message: 'ComicVine returned metadata we could not use. You can retry later.',
        retryable: true,
      }
    case 'persist_failed':
      return {
        message: 'ComicVine answered, but the metadata could not be saved. Retry to try again.',
        retryable: true,
      }
    default:
      return {
        message: 'ComicVine returned no usable metadata; you can retry later.',
        retryable: true,
      }
  }
}

/**
 * Direct exact-issue access for the Queue maintenance filters (#6204).
 *
 * The server returns only the matching issue rows (bounded per series). An
 * unmapped issue reuses the shared exact mapping control; an already-mapped
 * issue without provider art offers the existing exact-ID metadata refresh
 * instead of remapping. Neither action reads, rates, reorders or changes queue
 * membership, and neither requests sibling-series mappings.
 */
export default function QueueMaintenanceIssues({
  threadTitle,
  maintenance,
}: QueueMaintenanceIssuesProps) {
  const [refresh, setRefresh] = useState<Record<number, RefreshState>>({})

  const refreshCover = async (issue: ThreadMaintenanceIssue) => {
    if (refresh[issue.issue_id]?.status === 'pending') return
    setRefresh((prev) => ({
      ...prev,
      [issue.issue_id]: { status: 'pending' },
    }))
    try {
      const result = await comicVineApi.refreshMetadata(issue.issue_id)
      await invalidateAfterCoverRefresh(queryClient)
      const { message, retryable } = describeRefresh(result)
      setRefresh((prev) => ({
        ...prev,
        [issue.issue_id]: {
          // A retryable provider failure is not a successful repair; render it
          // with the danger styling so the reader knows the cover is still
          // missing and why a Retry is offered (#6204).
          status: retryable ? 'error' : 'success',
          message,
          retryable,
        },
      }))
    } catch {
      setRefresh((prev) => ({
        ...prev,
        [issue.issue_id]: {
          status: 'error',
          message: 'Cover refresh failed. Check your connection and retry.',
          retryable: true,
        },
      }))
    }
  }

  if (maintenance.affected_issues.length === 0) return null

  return (
    <div className="mt-2 w-full space-y-2 text-left" data-testid="queue-maintenance-issues">
      <p className="text-xs font-semibold text-[var(--theme-text-muted)]">
        {maintenance.affected_issue_count === 1
          ? '1 matching issue'
          : `${maintenance.affected_issue_count} matching issues`}
        {maintenance.unmapped_issue_count > 0 && (
          <span> · {maintenance.unmapped_issue_count} unmapped</span>
        )}
        {maintenance.mapped_missing_cover_count > 0 && (
          <span> · {maintenance.mapped_missing_cover_count} mapped without art</span>
        )}
      </p>
      <ul className="space-y-2">
        {maintenance.affected_issues.map((issue) => {
          const issueRefresh = refresh[issue.issue_id]
          return (
            <li
              key={issue.issue_id}
              className="rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-2.5 py-2"
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="min-w-0">
                  <p className="text-xs font-bold text-[var(--theme-text-primary)]">
                    #{issue.issue_number}
                    {issue.status === 'read' && (
                      <span className="ml-2 text-[10px] font-semibold uppercase tracking-wider text-[var(--theme-text-dim)]">
                        Read
                      </span>
                    )}
                  </p>
                  <p className="text-[10px] text-[var(--theme-text-dim)]">
                    {issue.has_confirmed_identity
                      ? 'Mapped, but no usable cover is stored'
                      : 'Not mapped to ComicVine yet'}
                  </p>
                </div>
                {issue.has_confirmed_identity ? (
                  issueRefresh?.retryable === false ? null : (
                    <button
                      type="button"
                      onClick={() => void refreshCover(issue)}
                      disabled={issueRefresh?.status === 'pending'}
                      className="inline-flex min-h-11 sm:min-h-9 items-center justify-center rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-comic-accent)] transition-colors hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
                      data-testid={`queue-maintenance-refresh-${issue.issue_id}`}
                    >
                      {issueRefresh?.status === 'pending' ? 'Refreshing…' : 'Retry cover'}
                    </button>
                  )
                ) : (
                  <ComicIssueMappingAction
                    issueId={issue.issue_id}
                    threadTitle={threadTitle}
                    issueNumber={issue.issue_number}
                    fetchEnabled={false}
                    compact
                  />
                )}
              </div>
              {issueRefresh?.message && (
                <p
                  role="status"
                  className={`mt-1 text-[11px] ${
                    issueRefresh.status === 'error'
                      ? 'text-[var(--theme-danger)]'
                      : 'text-[var(--theme-text-muted)]'
                  }`}
                >
                  {issueRefresh.message}
                </p>
              )}
            </li>
          )
        })}
      </ul>
      {maintenance.affected_issue_limit_reached && (
        <p className="text-[10px] text-[var(--theme-text-dim)]" data-testid="queue-maintenance-limit">
          Showing the first {maintenance.affected_issues.length} matching issues for{' '}
          {threadTitle}. Open the series to continue.
        </p>
      )}
    </div>
  )
}

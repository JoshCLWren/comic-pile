import { EligibilityExplanation } from '../../components/EligibilityExplanation'
import { ReadingBoundaryExplanation } from '../../components/ReadingBoundaryExplanation'
import { BoundaryRecoveryLinks } from '../../components/RecoveryActionLinks'
import type { useThreadBlockingInfo } from '../../hooks/useDependencies'
import type { useReadingBoundaries } from '../../hooks/useReadingBoundaries'
import type { indexIssueCards } from '../../hooks/useIssueCards'
import type { Thread } from '../../types'

interface NextIssueAvailabilitySectionProps {
  thread: Thread
  boundaryQuery: ReturnType<typeof useReadingBoundaries>
  legacyBlockingInfo: ReturnType<typeof useThreadBlockingInfo>
  cardsByIssue: ReturnType<typeof indexIssueCards>
}

/** The Next issue section: the canonical reading boundary, else the legacy blockers. */
export function NextIssueAvailabilitySection({
  thread, boundaryQuery, legacyBlockingInfo, cardsByIssue,
}: NextIssueAvailabilitySectionProps) {
  return (
    <section className="surface-panel rounded-xl p-3 md:p-4" aria-label="Next issue availability">
      <ReadingBoundaryExplanation
        explanation={boundaryQuery.data?.threads[thread.id]}
        isPending={boundaryQuery.isPending}
        isError={boundaryQuery.isError}
        cardsByIssue={cardsByIssue}
        onRetry={() => { void boundaryQuery.refetch() }}
        fallback={
          legacyBlockingInfo.isError ? (
            <div role="alert" className="text-sm text-[var(--theme-error)]">
              <p>Unable to load reading requirements.</p>
              <button type="button" className="min-h-11 underline" onClick={() => void legacyBlockingInfo.refetch()}>Retry requirements</button>
            </div>
          ) : legacyBlockingInfo.isPending ? (
            <p role="status" className="text-sm text-[var(--theme-text-muted)]">Loading reading requirements…</p>
          ) : (
            <EligibilityExplanation
              isBlocked={legacyBlockingInfo.data?.threads[thread.id]?.is_blocked ?? thread.is_blocked}
              reasons={legacyBlockingInfo.data?.threads[thread.id]?.blocking_reasons ?? thread.blocking_reasons}
              dependencies={legacyBlockingInfo.data?.threads[thread.id]?.blocking_dependencies}
              emptyLabel={thread.status === 'completed' ? 'Every issue is read' : thread.status !== 'active' ? 'Series is inactive' : thread.next_unread_issue_number ? `Next unread: #${thread.next_unread_issue_number}` : thread.total_issues == null && thread.issues_remaining > 0 ? 'Available now' : 'No available unread issue'}
            />
          )
        }
      />
      <BoundaryRecoveryLinks
        boundary={boundaryQuery.data?.threads[thread.id]}
        cardsByIssue={cardsByIssue}
      />
    </section>
  )
}

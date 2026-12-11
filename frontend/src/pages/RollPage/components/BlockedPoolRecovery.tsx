import { Link } from 'react-router-dom'
import { ReadingBoundaryExplanation } from '../../../components/ReadingBoundaryExplanation'
import type { BlockedPoolRecoveryState } from '../useBlockedPoolRecovery'
import { readingListIdForBlocker, readingRecoveryLinks } from '../../../utils/recoveryActions'

/**
 * Names the first readable comic and its blocker inside Roll's all-blocked
 * empty state (#6156). Presentation only: the evaluator's explanation, its
 * editor link and the shared recovery links are the same ones Reading List and
 * Queue render, so no dialog, mapping or undo workflow is forked here.
 */
export function BlockedPoolRecovery({ explanation, isPending, isError, retry }: BlockedPoolRecoveryState) {
  if (!isPending && !isError && !explanation) return null
  const blocker = explanation?.blockers.find((candidate) => candidate.waiting_on.length > 0)
  const waiting = blocker?.waiting_on[0]
  const owningListId = blocker && waiting ? readingListIdForBlocker(blocker, waiting) : null
  const links = explanation && blocker && waiting
    ? readingRecoveryLinks({
        threadId: explanation.thread_id,
        issueId: waiting.issue_id,
        listId: owningListId,
        reasons: [blocker.reason],
        blockers: [{
          label: blocker.reason,
          threadId: waiting.thread_id,
          issueId: waiting.issue_id,
          listId: owningListId,
        }],
      })
    : []
  return (
    <section
      aria-label="What is blocking Roll"
      data-testid="roll-blocked-pool-recovery"
      className="surface-panel space-y-2 rounded-xl p-3 text-left"
    >
      <ReadingBoundaryExplanation
        explanation={explanation ?? undefined}
        isPending={isPending}
        isError={isError}
        onRetry={retry}
        compact
      />
      {blocker && <p className="text-xs text-[var(--theme-text-muted)]">{blocker.reason}</p>}
      {links.length > 0 && (
        <ul aria-label="Fix the blocker" className="flex flex-wrap gap-2">
          {links.map((link) => (
            <li key={link.kind}>
              <Link
                to={link.to}
                data-testid={link.testId}
                className="action-quiet inline-flex min-h-11 items-center rounded-xl px-3 text-xs font-semibold"
              >
                {link.label}
              </Link>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}

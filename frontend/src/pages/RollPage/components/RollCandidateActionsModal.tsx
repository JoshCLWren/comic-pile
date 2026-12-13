import { useQuery } from '@tanstack/react-query'
import Modal from '../../../components/Modal'
import {
  ArrowDownIcon,
  ArrowUpIcon,
  BellIcon,
  BookOpenIcon,
  CursorArrowRaysIcon,
  MoonIcon,
  PencilSquareIcon,
} from '@heroicons/react/24/outline'
import { ComicIssueReadingCard } from '../../../components/ComicIssueReadingCard'
import StopReadingAction from '../../../components/StopReadingAction'
import {
  canSnoozeSeries,
  SNOOZE_REQUIRES_PENDING_SERIES_REASON,
} from '../../../components/snoozeAvailability'
import { useIssueCards } from '../../../hooks/useIssueCards'
import { queryKeys } from '../../../query/queryKeys'
import { issuesApi } from '../../../services/api-issues'
import type { IssueCard } from '../../../services/issueCardsApi'
import type { RollPoolThread } from '../../../types/roll'
import { getApiErrorDetail } from '../../../utils/apiError'

interface RollCandidateActionsModalProps {
  isOpen: boolean
  thread: RollPoolThread | null
  /** Already-loaded card projections; the inspected candidate reuses its own row. */
  candidateCards?: readonly IssueCard[] | null
  /** The reading session's pending thread; Snooze only acts on that series. */
  pendingThreadId: number | null
  snoozedThreads: RollPoolThread[]
  onClose: () => void
  /** `issueId` is the exact inspected issue, so a lookup-resolved read keeps it. */
  onAction: (action: string, issueId?: number) => void
}

/**
 * The single Roll candidate inspection surface (#6032).
 *
 * One shared Modal hosts the exact owned issue's canonical action card and the
 * existing series actions. The queue-list manual picker has no issue id, so a
 * single bounded next-unread lookup resolves the exact issue when inspection
 * opens; no issue is invented from a series title or cover. Opening, browsing
 * and closing only read data — every write still requires a separate explicit
 * action from this surface.
 */
export function RollCandidateActionsModal({
  isOpen,
  thread,
  candidateCards = null,
  pendingThreadId,
  snoozedThreads,
  onClose,
  onAction,
}: RollCandidateActionsModalProps) {
  const knownIssueId = thread?.issue_id ?? null
  const needsIssueLookup = isOpen && thread != null && knownIssueId == null
  const nextUnread = useQuery({
    queryKey: queryKeys.thread.nextUnreadIssue(thread?.id ?? 0),
    queryFn: async () => {
      const response = await issuesApi.list(thread!.id, {
        status: 'unread',
        page_size: 1,
      })
      return response.issues[0] ?? null
    },
    enabled: needsIssueLookup,
    retry: false,
    // Inspection must show the current next unread issue, not a cached id from
    // a previous open of the same series.
    staleTime: 0,
  })

  const resolvedIssue = knownIssueId == null ? nextUnread.data ?? null : null
  const issueId = knownIssueId ?? resolvedIssue?.id ?? null
  // A lookup-resolved issue is authoritative over the picker's projected number;
  // pairing the resolved id with the picker number would misidentify the issue.
  const issueNumber = resolvedIssue?.issue_number != null
    ? String(resolvedIssue.issue_number)
    : (thread?.issue_number ?? '')
  const matchingCard = candidateCards?.find((card) => card.issue_id === issueId) ?? null
  const status = (matchingCard?.status ?? resolvedIssue?.status) === 'read' ? 'read' : 'unread'
  const cards = useIssueCards(matchingCard || issueId == null ? [] : [issueId], {
    enabled: isOpen && matchingCard == null && issueId != null,
  })
  const card = matchingCard
    ?? cards.data?.find((item) => item.issue_id === issueId && item.issue_id != null)
    ?? null

  if (!isOpen || thread == null) return null

  const isSnoozed = snoozedThreads.some((entry) => entry.id === thread.id)
  const snoozeDisabled = !canSnoozeSeries({
    threadId: thread.id,
    isSnoozed,
    pendingThreadId,
  })
  const lookupPending = knownIssueId == null && nextUnread.isPending
  const lookupError = knownIssueId == null ? nextUnread.error : null
  const secondaryClass =
    'w-full py-3 px-4 bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] rounded-xl text-left text-sm font-black text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] transition-all flex items-center gap-3 disabled:opacity-50 disabled:cursor-not-allowed disabled:hover:bg-[var(--theme-bg-panel)]'

  return (
    <Modal
      isOpen
      title={thread.title}
      onClose={onClose}
      size="large"
      data-testid="roll-candidate-actions-modal"
    >
      <div className="min-w-0 space-y-4" data-testid="roll-candidate-actions-surface">
        <p className="text-xs text-[var(--theme-text-muted)]">
          Inspect this exact owned issue. Nothing rolls or changes until you choose an action.
        </p>

        {issueId != null && (
          <p
            data-testid="roll-candidate-exact-identity"
            className="text-sm font-bold text-[var(--theme-text-primary)]"
          >
            Exact issue: {thread.title}{issueNumber ? ` #${issueNumber}` : ''} · issue id {issueId}
          </p>
        )}
        {lookupPending && (
          <p role="status" className="text-sm text-[var(--theme-text-muted)]">
            Loading the exact unread issue…
          </p>
        )}
        {issueId == null && !lookupPending && (
          <div role="alert" className="space-y-2 text-sm">
            {lookupError ? (
              <p className="text-[var(--theme-danger)]">
                Could not resolve the exact owned issue: {getApiErrorDetail(lookupError)}
              </p>
            ) : (
              <p className="text-[var(--theme-text-muted)]">
                No individually tracked unread issue is known for {thread.title}. The existing
                manual reader can resolve the exact issue; no substitute issue is created here.
              </p>
            )}
            <button type="button" onClick={() => onAction('read')} className={secondaryClass}>
              <BookOpenIcon className="h-5 w-5 shrink-0" aria-hidden="true" />
              <span>Read in the reader</span>
            </button>
            {lookupError && (
              <button
                type="button"
                onClick={() => void nextUnread.refetch()}
                className="min-h-11 font-bold underline"
              >
                Retry issue lookup
              </button>
            )}
          </div>
        )}
        {cards.isError && !lookupPending && (
          <p role="alert" className="text-xs text-[var(--theme-danger)]">
            Cover and rating details are unavailable: {getApiErrorDetail(cards.error)}
            <button type="button" onClick={() => void cards.refetch()} className="ml-2 min-h-9 font-bold underline">
              Retry details
            </button>
          </p>
        )}

        {issueId != null && (
          <section className="min-w-0 space-y-2" aria-labelledby="roll-candidate-issue-actions-heading">
            <h3 id="roll-candidate-issue-actions-heading" className="text-sm font-bold text-[var(--theme-text-primary)]">
              Issue actions
            </h3>
            <button
              type="button"
              onClick={() => onAction('read', issueId)}
              className="w-full py-3 px-4 rounded-xl bg-[var(--theme-primary-action)] text-left text-sm font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] transition-colors flex items-center gap-3"
            >
              <BookOpenIcon className="h-5 w-5 shrink-0" aria-hidden="true" />
              <span>Read in the reader</span>
            </button>
            <ComicIssueReadingCard
              issueId={issueId}
              card={card}
              threadTitle={thread.title}
              issueNumber={issueNumber}
              status={status}
              rating={card?.rating ?? null}
              variant="compact"
              showReadingDetails
            />
          </section>
        )}

        <section className="min-w-0 space-y-2" aria-labelledby="roll-candidate-series-actions-heading">
          <h3 id="roll-candidate-series-actions-heading" className="text-sm font-bold text-[var(--theme-text-primary)]">
            Series actions
          </h3>
          <button type="button" onClick={() => onAction('set-current-issue')} className={secondaryClass}>
            <CursorArrowRaysIcon className="h-5 w-5 shrink-0" aria-hidden="true" />
            <span>Set Current Issue</span>
          </button>
          <button type="button" onClick={() => onAction('move-front')} className={secondaryClass}>
            <ArrowUpIcon className="h-5 w-5 shrink-0" aria-hidden="true" />
            <span>Move to Front</span>
          </button>
          <button type="button" onClick={() => onAction('move-back')} className={secondaryClass}>
            <ArrowDownIcon className="h-5 w-5 shrink-0" aria-hidden="true" />
            <span>Move to Back</span>
          </button>
          <button
            type="button"
            onClick={() => onAction('snooze')}
            disabled={snoozeDisabled}
            title={snoozeDisabled ? SNOOZE_REQUIRES_PENDING_SERIES_REASON : undefined}
            className={secondaryClass}
          >
            {isSnoozed
              ? <BellIcon className="h-5 w-5 shrink-0" aria-hidden="true" />
              : <MoonIcon className="h-5 w-5 shrink-0" aria-hidden="true" />}
            <span>{isSnoozed ? 'Unsnooze' : 'Snooze'}</span>
          </button>
          <button type="button" onClick={() => onAction('edit')} className={secondaryClass}>
            <PencilSquareIcon className="h-5 w-5 shrink-0" aria-hidden="true" />
            <span>Edit Series</span>
          </button>
          {/* The exact publishing series, so stopping here never requires the
              Queue detour the issue exists to remove (#6746). */}
          <StopReadingAction
            intent="series"
            threadId={thread.id}
            title={thread.title}
            className={secondaryClass}
          />
        </section>
      </div>
    </Modal>
  )
}

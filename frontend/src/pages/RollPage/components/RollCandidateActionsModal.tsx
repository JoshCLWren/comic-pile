import { useQuery, useQueryClient } from '@tanstack/react-query'
import Modal from '../../../components/Modal'
import {
  BookOpenIcon,
} from '@heroicons/react/24/outline'
import { useState } from 'react'
import { ComicIssueCard, ComicIssueCover } from '../../../components/ComicIssueCard'
import { ROLL_COVER_SIZE } from '../../../utils/coverImageSource'
import StopReadingSeriesAction from '../../../components/StopReadingSeriesAction'
import { TagSection } from '../../../components/Tags/TagSection'
import { ComicIdentity } from './ComicIdentity'
import {
  canSnoozeSeries,
  SNOOZE_REQUIRES_PENDING_SERIES_REASON,
} from '../../../components/snoozeAvailability'
import { useIssueCards } from '../../../hooks/useIssueCards'
import { useToast } from '../../../contexts/useToast'
import { queryKeys } from '../../../query/queryKeys'
import { applyIssueCardMutation, invalidateAfterQueueMutation } from '../../../query/cacheEffects'
import { issuesApi } from '../../../services/api-issues'
import { threadsApi } from '../../../services/api-threads'
import { issueCardsApi, newDirectIssueKey, type IssueCard } from '../../../services/issueCardsApi'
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
  /** Closes the whole inspection stack after an action completes. */
  onActionDone: () => void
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
  onActionDone,
  onAction,
}: RollCandidateActionsModalProps) {
  const queryClient = useQueryClient()
  const { showToast } = useToast()
  const [moreFor, setMoreFor] = useState<number | null>(null)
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
  const more = moreFor === thread.id
  const closeSheet = () => { setMoreFor(null); onClose() }
  const finishAction = () => { setMoreFor(null); onActionDone() }

  async function undoStoppedSeries(target: RollPoolThread) {
    try {
      await threadsApi.resumeReadingSeries({ thread_id: target.id })
      await invalidateAfterQueueMutation(queryClient)
    } catch (error: unknown) {
      showToast(getApiErrorDetail(error) || `Could not resume ${target.title}.`, 'error')
    }
  }

  function announceStopped(target: RollPoolThread) {
    showToast(`Stopped ${target.title}.`, 'success', {
      label: 'Undo',
      onClick: () => { void undoStoppedSeries(target) },
    })
  }

  async function undoMarkedRead(targetIssueId: number, label: string) {
    try {
      const response = await issueCardsApi.patchIssue(targetIssueId, {
        status: 'unread',
        idempotencyKey: newDirectIssueKey(),
      })
      await applyIssueCardMutation(queryClient, response)
    } catch (error: unknown) {
      showToast(getApiErrorDetail(error) || `Could not mark ${label} unread.`, 'error')
    }
  }

  function announceRead(targetIssueId: number, label: string) {
    showToast(`Marked ${label} read.`, 'success', {
      label: 'Undo',
      onClick: () => { void undoMarkedRead(targetIssueId, label) },
    })
  }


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

  const moreToggle = <button type="button" className={secondaryClass} aria-expanded={more} onClick={() => setMoreFor(more ? null : thread.id)}>More</button>

  return (
    <Modal
      isOpen
      title={thread.title}
      onClose={closeSheet}
      size="large"
      data-testid="roll-candidate-actions-modal"
    >
      <div className="min-w-0 space-y-4" data-testid="roll-candidate-actions-surface">
        {issueId != null && (
          <div className="flex items-center gap-3" data-testid="roll-candidate-exact-identity">
            <ComicIssueCover displaySize={ROLL_COVER_SIZE} issueId={issueId} threadTitle={thread.title} issueNumber={issueNumber}
              coverImageUrl={card?.cover_image_url ?? null} coverPending={!card} variant="compact" />
            <span className="font-bold"><span className="sr-only">Exact issue: </span>{thread.title}{issueNumber ? ` #${issueNumber}` : ''}<span className="sr-only"> · issue id {issueId}</span></span>
          </div>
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
              <span>Read now</span>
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

        <div className="grid grid-cols-2 gap-2">
          {issueId != null && <button type="button" onClick={() => onAction('read', issueId)} className={secondaryClass}>Read now</button>}
          <StopReadingSeriesAction
            threadId={thread.id}
            seriesTitle={thread.title}
            showSeriesTitle
            className={secondaryClass}
            onStopped={() => {
              finishAction()
              announceStopped(thread)
            }}
          />
          <button type="button" disabled={snoozeDisabled} onClick={() => onAction('snooze')}
            title={snoozeDisabled ? SNOOZE_REQUIRES_PENDING_SERIES_REASON : undefined} className={secondaryClass}>
            {isSnoozed ? 'Unsnooze' : 'Snooze'}
          </button>
          <button type="button" className={secondaryClass} onClick={() => onAction('move-front')}>Move to Front</button>
        </div>
        {issueId != null && <ComicIssueCard issueId={issueId} card={card} threadTitle={thread.title} issueNumber={issueNumber}
          status={status} variant="compact" showMapping={more} showStopReading={false} showCover={false} hideIdentity readerActionProvided beforeMapping={moreToggle}
          onReadSaved={() => {
            finishAction()
            announceRead(issueId, issueNumber ? `${thread.title} #${issueNumber}` : thread.title)
          }} />}
        {issueId == null && moreToggle}
        {more && <div className="space-y-2">
          {issueId != null && <>
            <ComicIdentity issueId={issueId} loadRelatedOnOpen showPrediction />
            <TagSection targetType="Issue" targetId={issueId} targetLabel={`${thread.title} #${issueNumber}`} />
          </>}
          <button type="button" className={secondaryClass} onClick={() => onAction('set-current-issue')}>Set Current Issue</button>
          <button type="button" className={secondaryClass} onClick={() => onAction('move-back')}>Move to Back</button>
          <button type="button" className={secondaryClass} onClick={() => onAction('edit')}>Edit Series</button>
        </div>}
      </div>
    </Modal>
  )
}

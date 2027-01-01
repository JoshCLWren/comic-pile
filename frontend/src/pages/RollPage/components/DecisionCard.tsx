import { queueConsequence } from '../../../utils/likedThreshold'
import { useLikedThreshold } from '../../../hooks/useLikedThreshold'
import { useEffect, useId, useState } from 'react'
import GlossaryLink from '../../../components/GlossaryLink'
import { ComicIssueRatingSlider } from '../../../components/ComicIssueCard'
import { getRatingColorClass } from '../utils'
import {
  rollPrimaryActionClass,
  readerPrimaryActionClass,
  rollSecondaryActionClass,
  rollSecondaryActionGroupClass,
  rollUtilityActionClass,
} from '../actionClasses'
import type { RatingThread } from '../types'
import { RollErrorNotice } from './RollErrorNotice'
import { AffinityEstimate } from './IssueAffinityPanel'
import type { IssueAffinityResponse } from '../../../services/api-issues'
import OverflowMenu, { type OverflowMenuItem } from '../../../components/OverflowMenu'
import { useStopReadingDialog } from '../../../hooks/useStopReadingDialog'

interface DecisionCardProps {
  offerManageSlot?: (slot: HTMLDivElement | null) => void
  onBeginReading?: () => void
  activeRatingThread: RatingThread | null
  manual?: boolean
  embeddedReader?: boolean
  alreadyRead?: boolean
  currentDie: number
  rating: number | null
  predictedDie: number
  errorMessage: string
  rateIsPending: boolean
  rerollIsPending?: boolean
  /** The rating prediction, folded into this card instead of a separate panel. */
  prediction?: IssueAffinityResponse
  predictionIsPending?: boolean
  predictionIsError?: boolean
  onUpdateRating: (value: string) => void
  onSubmitRating: (finishSession: boolean) => void
  onReroll?: () => Promise<void>
  onResetDice?: () => void
  onCancel: () => void
  /** Opens the existing manual series picker (#7543). */
  onOpenOverride?: () => void
}

/**
 * DecisionCard component displays the rating interface after a user rolls a comic.
 *
 * Key features:
 * - Rating slider with visual feedback based on rating value
 * - Die readout that reports the truthful die outcome for the active mode
 * - Action buttons for saving, rolling again, and canceling
 */
export function DecisionCard({
  activeRatingThread,
  onBeginReading,
  offerManageSlot,
  manual = false,
  embeddedReader = false,
  alreadyRead = false,
  currentDie,
  rating,
  predictedDie,
  prediction,
  predictionIsPending = false,
  predictionIsError = false,
  errorMessage,
  rateIsPending,
  onUpdateRating,
  onSubmitRating,
  onReroll,
  rerollIsPending = false,
  onCancel,
  onResetDice,
  onOpenOverride,
}: DecisionCardProps) {
  // This card only mounts inside the rating panel, so its liked-line read is
  // scoped to the panel and never to Roll's mount (#4276).
  const likedThreshold = useLikedThreshold({ enabled: activeRatingThread != null })
  const snoozeDescriptionId = useId()
  const issuesRemaining = activeRatingThread?.issues_remaining ?? 0
  const isLastIssue = !manual && issuesRemaining === 1
  const predictionIssueId = activeRatingThread?.issue_id ?? activeRatingThread?.next_issue_id ?? null
  const threadTitle = activeRatingThread?.title ?? null
  const issueNumber = activeRatingThread?.next_issue_number ?? activeRatingThread?.issue_number ?? null
  // The offer can name a different issue from the queue's next unread frontier.
  const ratedNumber = activeRatingThread?.issue_number ?? activeRatingThread?.next_issue_number
  const ratedComic = threadTitle && ratedNumber != null
    ? `${threadTitle} #${String(ratedNumber).replace(/^#/, '')}` : threadTitle ?? 'this comic'
  const dieChange = predictedDie === currentDie ? 'Your next die stays the same size.'
    : predictedDie < currentDie ? 'Your next die gets smaller.' : 'Your next die gets bigger.'
  // #8338: a manual save is a real rating, so the manual workspace reports the
  // same die outcome as a rolled result instead of promising no move.
  const [copyStatus, setCopyStatus] = useState<'idle' | 'copied' | 'failed'>('idle')
  const stopReading = useStopReadingDialog()

  // #7543: the rare, consequential actions leave the primary row and keep one
  // discoverable management surface. The labels say what each does; the
  // descriptions match the handlers' real effects (stop the series through the
  // shared confirmation, or open the existing manual picker).
  const manageItems: OverflowMenuItem[] = []
  const ratingThreadId = activeRatingThread?.id ?? null
  if (ratingThreadId != null && !embeddedReader) {
    manageItems.push({
      key: 'stop-reading-this-series',
      label: 'Stop reading this series',
      ariaLabel: 'Stop reading this series',
      description: 'Drops its unread issues from your reading order. Reading history and ratings stay.',
      disabled: rateIsPending,
      onSelect: () => stopReading.start(ratingThreadId, threadTitle ?? 'this series'),
    })
  }
  if (onOpenOverride) {
    manageItems.push({
      key: 'pick-manually',
      label: 'Pick manually',
      ariaLabel: 'Pick manually',
      description: 'Choose a specific series to read directly.',
      onSelect: onOpenOverride,
    })
  }

  useEffect(() => {
    setCopyStatus('idle')
  }, [threadTitle, issueNumber])

  async function handleCopyComicReference() {
    if (!threadTitle || issueNumber == null) return

    try {
      await navigator.clipboard.writeText(`${threadTitle} ${issueNumber}`)
      setCopyStatus('copied')
    } catch {
      setCopyStatus('failed')
    }
  }

  return (
    <section
      aria-label={onBeginReading ? 'Comic actions' : undefined}
      aria-labelledby={onBeginReading ? undefined : 'decision-heading'}
      className={onBeginReading ? undefined : "space-y-3 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3 md:p-4"}
      data-testid="decision-card"
    >
      {!onBeginReading && <>
      <div className="flex items-center justify-between gap-2 border-b border-[var(--theme-border)] pb-2">
        <h3
          id="decision-heading"
          className="text-base font-bold text-[var(--theme-text-primary)]"
        >
          Your rating
        </h3>
        {threadTitle && issueNumber != null && (
          <button
            type="button"
            onClick={handleCopyComicReference}
            disabled={!threadTitle}
            className={`min-h-9 shrink-0 ${rollUtilityActionClass(copyStatus)}`}
            aria-label={`Copy ${threadTitle} ${issueNumber}`}
            aria-live="polite"
            data-testid="copy-title-button"
          >
            <svg
              className="h-3.5 w-3.5 shrink-0"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="M4 4.5A2.5 2.5 0 0 1 6.5 2H11a3 3 0 0 1 3 3v17a3 3 0 0 0-3-3H6.5A2.5 2.5 0 0 0 4 21.5v-17Z"></path>
              <path d="M20 4.5A2.5 2.5 0 0 0 17.5 2H14"></path>
              <path d="M20 4.5v17A2.5 2.5 0 0 0 17.5 19H14"></path>
            </svg>
            {copyStatus === 'copied' ? 'Copied' : copyStatus === 'failed' ? 'Retry' : 'Copy title'}
          </button>
        )}
      </div>

      {copyStatus === 'failed' ? (
        <p role="status" className="text-[13px] font-bold text-[var(--theme-error)]">
          Copy failed. Use Retry to try again.
        </p>
      ) : null}

      <div className="flex items-end justify-between gap-3">
        <div className="min-w-0 flex-1 space-y-1">
          <p id="rating-value" className={`font-black max-md:text-sm md:text-5xl ${getRatingColorClass(rating, likedThreshold)}`}>
            {rating === null ? '–' : rating.toFixed(1)}
          </p>
          {!embeddedReader && <p className="text-[13px] font-bold text-[var(--theme-text-muted)]">
            <GlossaryLink id="die-size">d{currentDie} → d{predictedDie}</GlossaryLink>
          </p>}
        </div>
      </div>

      {/* #7751: the prediction lives with the rating it seeds, not as a
          separate panel beside the comic identity. Manual reads keep their
          own direct-read surface. */}
      {!manual && predictionIssueId != null && (
        <AffinityEstimate
          data={prediction}
          isPending={predictionIsPending}
          isError={predictionIsError}
        />
      )}

      <ComicIssueRatingSlider
        value={rating}
        onChange={onUpdateRating}
        inputId="rating-input"
        describedBy="rating-value queue-effect"
        showScaleNote={false}
        showValue={false}
        emptyStartValue={likedThreshold}
        likedThreshold={likedThreshold}
        phoneStars
      />

      <p id="queue-effect" className="text-[13px] font-bold leading-relaxed text-[var(--theme-text-muted)]">
        {rating === null
          ? 'Pick a rating first.'
          : embeddedReader ? 'Ready to save.' : manual ? <>
            Steps your die like any rating.{' '}
            <span>Keeps your position in My Comics and any pending roll unchanged.</span>{' '}
            {dieChange}
          </> : <>
            Rate {ratedComic} to finish.{' '}
            <span>{isLastIssue ? 'Finishes this series and removes it from My Comics.' : queueConsequence(rating, likedThreshold)}</span>{' '}
            {dieChange}
          </>}
      </p>

      {isLastIssue && (
        <div className="rounded-xl border border-[var(--theme-warning)]/30 bg-[var(--theme-warning)]/10 p-3 text-center">
          <p className="text-[13px] font-semibold text-[var(--theme-warning)]">
            This is the last issue in the series
          </p>
        </div>
      )}

      </>}
      <RollErrorNotice message={errorMessage} onResetDice={onResetDice} />

      <div
        className={onBeginReading ? "w-full space-y-2" : "w-full space-y-2 pt-3 pb-3 md:pt-1 md:pb-0 border-t border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-0 surface-glass"}
        data-testid="rating-actions"
      >
        {onBeginReading ? (
          <button type="button" className={rollPrimaryActionClass} data-testid="read-offer" onClick={onBeginReading}>Read it</button>
        ) : <button
          type="button"
          onClick={() => onSubmitRating(false)}
          disabled={rateIsPending || rating === null}
          aria-describedby={rating === null ? 'queue-effect' : undefined}
          data-testid="save-and-continue"
          className={manual ? readerPrimaryActionClass : rollPrimaryActionClass}
        >
          {rateIsPending ? 'Saving…' : alreadyRead ? 'Save rating' : manual ? 'Mark read and save' : isLastIssue ? 'Mark read & complete' : 'Mark read & save'}
        </button>}

        <div
          className={onBeginReading ? "flex flex-wrap gap-2 [&>button]:flex-auto" : rollSecondaryActionGroupClass}
          data-testid="rating-secondary-actions"
        >
          {onReroll && (
            <button
              type="button"
              onClick={() => { void onReroll() }}
              disabled={rerollIsPending}
              aria-describedby={snoozeDescriptionId}
              data-testid="reroll-offer"
              className={rollSecondaryActionClass}
            >
              {rerollIsPending ? 'Rolling…' : 'Snooze & roll again'}
            </button>
          )}
          {!embeddedReader && <button
            type="button"
            onClick={onCancel}
            disabled={manual && rateIsPending}
            data-testid="cancel-roll"
            className={rollSecondaryActionClass}
          >
            {manual ? 'Back' : onBeginReading ? 'Cancel' : 'Cancel roll'}
          </button>}
          {onBeginReading && offerManageSlot ? <div className="shrink-0" ref={offerManageSlot} /> : manageItems.length > 0 && (
            <OverflowMenu
              label="Manage"
              triggerTestId="roll-manage-menu"
              triggerContent={(
                <>
                  Manage
                  <span aria-hidden="true">&#x22EF;</span>
                </>
              )}
              triggerClassName={`${rollUtilityActionClass()} min-h-11`}
              items={manageItems}
            />
          )}
        </div>
        {stopReading.dialog}
        {onReroll && (
          <p id={snoozeDescriptionId} className="text-[13px] text-[var(--theme-text-muted)]">
            This series stays out of rolls until tomorrow.
          </p>
        )}
      </div>
    </section>
  )
}
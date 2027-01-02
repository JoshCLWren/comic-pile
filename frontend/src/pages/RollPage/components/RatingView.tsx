import { useState } from 'react'
import { requestSemanticScroll } from '../../../scroll/scrollCoordinator'
import { beginReadingOffer, type RollPendingSelection } from '../../../state/rollPendingSelection'
import type { RatingViewData } from '../useRatingView'
import {
  ROLL_WORKSPACE_GUTTER,
  ROLL_WORKSPACE_MAX_WIDTH,
  ROLL_WORKSPACE_TRACKS,
} from '../workspaceLayout'
import { NextComic } from './NextComic'
import { ComicPillar } from './ComicPillar'
import { DecisionCard } from './DecisionCard'
import { OptionalReadingCards } from './OptionalReadingCards'

interface RatingViewProps {
  pending?: RollPendingSelection | null
  data: RatingViewData
  coverUrl?: string | null
  manual?: boolean
  alreadyRead?: boolean
  /**
   * The host shell already owns the comic pillar (cover, identity, mapping,
   * tags); render only the decision and optional reading regions.
   */
  embedded?: boolean
  /**
   * #7411: the phone winning-Rate Back control is absolutely placed at the
   * top-left of the stage. Reserve its vertical footprint on phones so the
   * ComicPillar cover starts below the control instead of under it. Desktop
   * keeps the normal padding so the workspace geometry never changes.
   */
  phoneBackClearance?: boolean
  /** Opens the existing manual series picker from the result's Manage menu. */
  onOpenOverride?: () => void
  /**
   * True while a Roll is in flight or its result is still settling. Gates the
   * heavy creator-summaries read to the settled result (#7491).
   */
  rollPending?: boolean
}

export function RatingView({
  data,
  pending,
  coverUrl,
  manual = false,
  alreadyRead = false,
  embedded = false,
  phoneBackClearance = false,
  onOpenOverride,
  rollPending = false,
}: RatingViewProps) {
  const {
    activeRatingThread,
    currentDie,
    rating,
    predictedDie,
    errorMessage,
    rateIsPending,
    onUpdateRating,
    onSubmitRating,
    onReroll,
    rerollIsPending,
    onCancel,
    onRefreshThread,
    readerContext,
    isReaderContextLoading,
    ratingViewTopRef,
  } = data
  // Local component state (identity, tags, mapping, cards) resets with each
  // offered issue so no frame can pair the new title with the old issue's
  // ComicVine identity, cover or controls (#7519).
  const optionalCardsKey = data.activeRatingThread?.issue_id
    ?? data.activeRatingThread?.next_issue_id
    ?? data.activeRatingThread?.id
    ?? 'none'

  const [manageSlot, setManageSlot] = useState<HTMLDivElement | null>(null)
  const onBeginReading = !manual && pending?.reading === false && activeRatingThread?.id === pending.threadId
    && (activeRatingThread.issue_id ?? null) === pending.issueId
    ? () => {
        beginReadingOffer(pending.userId, pending.threadId, pending.issueId)
        // Read it can sit below the fold, and the form replaces the offer in
        // place. Show its start again (#2286), and keep keyboard focus there.
        ratingViewTopRef?.current?.focus({ preventScroll: true })
        requestSemanticScroll(() => {
          ratingViewTopRef?.current?.scrollIntoView?.({ block: 'start' })
        })
      }
    : undefined
  const decision = (
    <DecisionCard
      onBeginReading={onBeginReading}
      offerManageSlot={setManageSlot}
      embeddedReader={manual && embedded}
      key={`decision-${optionalCardsKey}`}
      activeRatingThread={activeRatingThread}
      currentDie={currentDie}
      manual={manual}
      alreadyRead={alreadyRead}
      rating={rating}
      predictedDie={predictedDie}
      prediction={data.prediction}
      predictionIsPending={data.predictionIsPending}
      predictionIsError={data.predictionIsError}
      errorMessage={errorMessage}
      rateIsPending={rateIsPending}
      onUpdateRating={onUpdateRating}
      onSubmitRating={onSubmitRating}
      onReroll={onReroll}
      onResetDice={data.onResetDice}
      rerollIsPending={rerollIsPending}
      onCancel={onCancel}
      onOpenOverride={onOpenOverride}
    />
  )

    return (
      <div
        ref={ratingViewTopRef}
        data-testid="rating-view-top"
        tabIndex={-1}
        className={`relative z-10 space-y-4 ${phoneBackClearance ? 'px-3 pt-16 pb-3 md:p-4' : 'p-3 md:p-4'} focus:outline-none`}
      >
      {onBeginReading && activeRatingThread && (
        <NextComic thread={activeRatingThread} coverUrl={coverUrl}>{decision}</NextComic>
      )}
      <div
        className={`grid items-start ${ROLL_WORKSPACE_GUTTER} ${ROLL_WORKSPACE_MAX_WIDTH} lg:justify-center ${embedded ? '' : ROLL_WORKSPACE_TRACKS}`}
        data-testid="rating-pillars-grid"
      >
        {!embedded && (
          <div className="cover-wall-backing reading-surface min-w-0 p-3" data-testid="rating-region-comic">
            <ComicPillar
              key={`comic-${optionalCardsKey}`}
              activeRatingThread={activeRatingThread}
              coverUrl={coverUrl}
              manual={manual}
              onRefreshThread={onRefreshThread}
              rollPending={rollPending}
              offerDetails={Boolean(onBeginReading)}
              offerManageSlot={manageSlot}
              onRemoveFromQueue={onCancel}
              onOpenOverride={onOpenOverride}
            />
          </div>
        )}

        <div className="min-w-0 space-y-4 w-full lg:w-auto lg:sticky lg:top-4" data-testid="rating-region-decision">
          {!onBeginReading && decision}

          <OptionalReadingCards
            key={`reading-${optionalCardsKey}`}
            activeRatingThread={data.activeRatingThread}
            readerContext={readerContext}
            isReaderContextLoading={isReaderContextLoading}
            readerContextError={data.readerContextError}
            readingContextRequested={data.readingContextRequested}
            readingBoundariesRequested={data.readingBoundariesRequested}
            readingBoundary={data.readingBoundary}
            readingBoundaryPending={data.readingBoundaryPending}
            readingBoundaryError={data.readingBoundaryError}
            onRetryBoundaries={data.onRetryBoundaries}
            readingOrders={data.readingOrders}
            readingOrdersIsLoading={data.readingOrdersIsLoading}
            readingOrdersError={data.readingOrdersError}
            connectedThreads={data.connectedThreads}
            connectedThreadsIsLoading={data.connectedThreadsIsLoading}
            connectedThreadsError={data.connectedThreadsError}
            onShowContext={data.onShowContext}
            onShowBoundaries={data.onShowBoundaries}
          />
        </div>
      </div>
    </div>
  )
}

import type { RatingViewData } from '../useRatingView'
import {
  ROLL_WORKSPACE_GUTTER,
  ROLL_WORKSPACE_MAX_WIDTH,
  ROLL_WORKSPACE_TRACKS,
} from '../workspaceLayout'
import { ComicPillar } from './ComicPillar'
import { DecisionCard } from './DecisionCard'
import { OptionalReadingCards } from './OptionalReadingCards'

interface RatingViewProps {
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
   * heavy creator-summaries and affinity reads to the settled result (#7491).
   */
  rollPending?: boolean
}

export function RatingView({
  data,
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
  // Local card open state resets with each rated issue so an opened surface
  // can never leak into the next rating session.
  const optionalCardsKey = data.activeRatingThread?.issue_id ?? data.activeRatingThread?.id ?? 'none'

    return (
      <div
        ref={ratingViewTopRef}
        data-testid="rating-view-top"
        tabIndex={-1}
        className={`relative z-10 space-y-4 ${phoneBackClearance ? 'px-3 pt-16 pb-3 md:p-4' : 'p-3 md:p-4'} focus:outline-none`}
      >
      <div
        className={`grid items-start ${ROLL_WORKSPACE_GUTTER} ${ROLL_WORKSPACE_MAX_WIDTH} lg:justify-center ${embedded ? '' : ROLL_WORKSPACE_TRACKS}`}
        data-testid="rating-pillars-grid"
      >
        {!embedded && (
          <div className="min-w-0" data-testid="rating-region-comic">
            <ComicPillar
              activeRatingThread={activeRatingThread}
              coverUrl={coverUrl}
              currentDie={currentDie}
              manual={manual}
              onRefreshThread={onRefreshThread}
              rollPending={rollPending}
            />
          </div>
        )}

        <div className="min-w-0 space-y-4 w-full lg:w-auto lg:sticky lg:top-4" data-testid="rating-region-decision">
          <DecisionCard
            activeRatingThread={activeRatingThread}
            currentDie={currentDie}
            manual={manual}
            alreadyRead={alreadyRead}
            rating={rating}
            predictedDie={predictedDie}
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

          <OptionalReadingCards
            key={optionalCardsKey}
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

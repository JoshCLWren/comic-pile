import { useCallback, useEffect, useRef } from 'react'
import { useIssueAffinity } from '../../hooks/useIssueAffinity'
import type { IssueAffinityResponse } from '../../services/api-issues'
import type { RatingThread } from './types'
import { predictedRating } from './ratingPrediction'

interface UseRollRatingPredictionParams {
  activeRatingThread: RatingThread | null
  isRatingView: boolean
  isRolling: boolean
  setRating: (value: number | null) => void
}

export interface RollRatingPrediction {
  /** The affinity response for the exact issue, once it answers. */
  prediction?: IssueAffinityResponse
  /** The half-step value that seeds a pristine rating, or null. */
  predictedRating: number | null
  isPending: boolean
  isError: boolean
  /** The reader moved the control: a late prediction must not replace it. */
  markPicked: () => void
  /** A new rating session starts pristine again. */
  resetPicked: () => void
}

/**
 * Owns the rating prediction for the open rating session: the exact-issue
 * affinity read, the value that seeds a pristine rating, and the guard that
 * keeps a late prediction from replacing the reader's pick (#7751).
 */
export function useRollRatingPrediction({
  activeRatingThread,
  isRatingView,
  isRolling,
  setRating,
}: UseRollRatingPredictionParams): RollRatingPrediction {
  const pickedRef = useRef(false)
  const issueId = activeRatingThread?.issue_id ?? activeRatingThread?.next_issue_id ?? null
  // The prediction belongs to the rating area, so it reads only while that
  // area is open. A roll in flight keeps it idle: the prediction is heavy and
  // must never compete with the offer (#7491).
  const affinity = useIssueAffinity(isRatingView ? issueId : null, { rollPending: isRolling })
  // Match the response to the issue that requested it: a suppressed duplicate
  // resolves to its canonical id, and a previous issue's late result must not
  // read as this one's prediction.
  const prediction = affinity.data?.requestedIssueId === issueId
    ? affinity.data.prediction
    : undefined
  const predicted = predictedRating(prediction)

  const markPicked = useCallback(() => { pickedRef.current = true }, [])
  const resetPicked = useCallback(() => { pickedRef.current = false }, [])

  // One rating session per offered issue. Re-entering (or hydrating a pending
  // read) resets the pristine flag so the new issue's prediction may fill it;
  // metadata refreshes of the same issue keep the reader's pick.
  const targetKey = activeRatingThread ? `${activeRatingThread.id}:${issueId ?? 'none'}` : null
  useEffect(() => {
    pickedRef.current = false
  }, [targetKey])

  // Fill a pristine rating from the prediction. The reader's own pick always
  // wins, including one made while a slow prediction was still in flight
  // (#7751); a failed or missing prediction leaves the 3.5 floor in place.
  useEffect(() => {
    if (!isRatingView) return
    if (pickedRef.current) return
    if (predicted == null) return
    setRating(predicted)
  }, [isRatingView, predicted, setRating])

  return {
    prediction,
    predictedRating: predicted,
    isPending: issueId != null && affinity.isPending,
    isError: issueId != null && affinity.isError,
    markPicked,
    resetPicked,
  }
}

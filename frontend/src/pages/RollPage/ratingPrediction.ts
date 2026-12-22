import type { IssueAffinityResponse } from '../../services/api-issues'

/**
 * Rating floor when the affinity read has no usable prediction.
 *
 * This mirrors `DEFAULT_ESTIMATE` in `native/roll-service/src/affinity.rs`.
 * The API already returns that exact value for an owned target without
 * evidence; the client only needs it before the response arrives (or after a
 * failed/slow read), so it never invents a second default.
 */
export const DEFAULT_ESTIMATE = 3.5

/** The rating scale is 0.5–5.0 in half steps; a prediction must land on it. */
export function roundToRatingStep(value: number): number {
  const clamped = Math.min(5, Math.max(0.5, value))
  return Math.round(clamped * 2) / 2
}

/**
 * The predicted rating the reader should start at, or null when the response
 * carries no usable prediction (insufficient evidence/history, malformed, or
 * still loading). Callers keep `DEFAULT_ESTIMATE` in that case.
 */
export function predictedRating(
  prediction: Pick<IssueAffinityResponse, 'status' | 'estimate'> | undefined,
): number | null {
  if (prediction?.status !== 'ready') return null
  const estimate = prediction.estimate
  if (typeof estimate !== 'number' || !Number.isFinite(estimate)) return null
  return roundToRatingStep(estimate)
}

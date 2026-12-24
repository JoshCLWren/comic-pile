import { getApiErrorDetail, isIndeterminateApiOutcome } from '../../utils/apiError'

export function ratingSaveError(error: unknown): string {
  return isIndeterminateApiOutcome(error)
    ? "We couldn't confirm the rating. Choose Save again to retry."
    : getApiErrorDetail(error)
}

import axios from 'axios'
import { isObject, isString } from './runtimeChecks'

/** Read the reader-facing message from an adoption API failure envelope. */
export function adoptionErrorMessage(error: Error, fallback: string): string {
  if (axios.isAxiosError(error)) {
    const detail = error.response?.data?.detail
    if (isString(detail) && detail.trim()) return detail
    if (detail && isObject(detail) && 'message' in detail && isString(detail.message)) {
      return detail.message
    }
  }
  return error instanceof Error && error.message ? error.message : fallback
}

/**
 * A 409 that says the source was already adopted is not a stale preview (#6634).
 * Treating it as stale would tell the reader to refresh and offer a second add,
 * which is exactly the silent reuse this fix stops.
 */
export function isAlreadyAdoptedConflict(error: unknown): boolean {
  if (!axios.isAxiosError(error) || error.response?.status !== 409) return false
  const detail: unknown = error.response.data?.detail
  return isObject(detail) && detail.code === 'already_adopted'
}

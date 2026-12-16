import axios from 'axios'
import { isAmbiguousNetworkFailure } from '../hooks/ambiguousNetworkFailure'
import { isNumber, isObject, isString } from './runtimeChecks'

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

/**
 * The canonical owned Reading List named by an already-adopted conflict
 * (#7110). Returns null when the server omitted a valid positive list ID so
 * the UI never invents a navigation target.
 */
export function alreadyAdoptedListId(error: unknown): number | null {
  if (!axios.isAxiosError(error) || !isAlreadyAdoptedConflict(error)) return null
  const detail: unknown = error.response?.data?.detail
  if (!isObject(detail)) return null
  const listId = detail.custom_cbl_list_id
  return isNumber(listId) && Number.isInteger(listId) && listId > 0 ? listId : null
}

/**
 * Adoption-specific ambiguous failures (#7110): an HTTP response can still
 * leave the commit outcome unknown. The adoption handler maps a database
 * outage and an application request timeout to 503, and a gateway or edge
 * can answer 408/502/504 after the server committed but before its response
 * reached the browser. A lost connection or client timeout is ambiguous for
 * the same reason. This is deliberately adoption-scoped — the shared network
 * helper keeps rejecting every HTTP response, so no other mutation gains a
 * global 503 retry. The durable server receipt (keyed by the frozen
 * fingerprint including the idempotency key) is what resolves the ambiguity
 * on retry.
 */
export function isAmbiguousAdoptionFailure(error: unknown): boolean {
  if (isAmbiguousNetworkFailure(error)) return true
  if (!axios.isAxiosError(error)) return false
  const status = error.response?.status
  return status === 408 || status === 502 || status === 503 || status === 504
}

/** Truthful outcome classes for one adoption commit attempt (#7110). */
export type AdoptionFailureKind =
  | 'ambiguous'
  | 'stale_preview'
  | 'already_adopted'
  | 'validation'
  | 'confirmed_failure'

/**
 * Classify one adoption failure. `ambiguous` means the write may have
 * committed and only the frozen receipt replay can tell; `validation` is a
 * 422 the reader can correct; `confirmed_failure` is a definite refusal or
 * server error whose message may be shown as the outcome.
 */
export function adoptionFailureKind(error: unknown): AdoptionFailureKind {
  if (axios.isAxiosError(error)) {
    const status = error.response?.status
    if (status === 409) {
      return isAlreadyAdoptedConflict(error) ? 'already_adopted' : 'stale_preview'
    }
    if (status === 422) return 'validation'
  }
  if (isAmbiguousAdoptionFailure(error)) return 'ambiguous'
  return 'confirmed_failure'
}

/**
 * Bounded adoption recovery (#7110): run one attempt; on an ambiguous
 * failure replay the exact same attempt once — callers pass a closure over
 * the frozen request, so the server fingerprint matches its durable receipt
 * and replays instead of writing twice. A second ambiguous outcome surfaces
 * the first error (still unknown); a definite retry answer (stale,
 * already-adopted, validation, confirmed) replaces it truthfully.
 */
export async function recoverAmbiguousAdoption<T>(attempt: () => Promise<T>): Promise<T> {
  try {
    return await attempt()
  } catch (error) {
    if (adoptionFailureKind(error) !== 'ambiguous') throw error
    try {
      return await attempt()
    } catch (retryError) {
      throw adoptionFailureKind(retryError) === 'ambiguous' ? error : retryError
    }
  }
}

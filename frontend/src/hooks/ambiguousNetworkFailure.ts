import { isNonNullObject } from '../utils/runtimeChecks'

/**
 * A request that failed without any HTTP response (timeout, dropped
 * connection): the server may or may not have committed it.
 */

export function isAmbiguousNetworkFailure(error: unknown): boolean {
  if (!error || !isNonNullObject(error)) return false

  // SAFETY: isNonNullObject(error) above guarantees a readable object; the cast only widens to optional fields.
  const candidate = error as { code?: string; message?: string; response?: unknown }
  if (candidate.response) return false

  return candidate.code === 'ECONNABORTED'
    || candidate.code === 'ETIMEDOUT'
    || candidate.message?.toLowerCase().includes('timeout') === true
    || candidate.message === 'Network Error'
}

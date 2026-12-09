import axios from 'axios'
import {
  isNonNullObject,
  isObject,
  hasProperty,
  isString,
  isNumber,
  type JsonRecord,
  type JsonValue,
} from './runtimeChecks'

export type ApiErrorPayload = { detail?: JsonValue }
export type ApiLikeError = { response?: { status?: number; data?: ApiErrorPayload } }

const GENERIC_NETWORK_ERRORS = ['Network Error', 'Failed to fetch', 'Network request failed']

function isGenericNetworkError(message: string): boolean {
  return GENERIC_NETWORK_ERRORS.includes(message)
}

/**
 * Render a FastAPI-style `detail` value as human-readable text.
 *
 * #5951: the v2 thread PATCH stale-snapshot 409 emits `detail` as an object
 * (`{code, message, current}`), not a string. Formatting that object directly
 * produced "Failed to save series: [object Object]" in the Edit Series error
 * banner, hiding the server message the reader needs in order to retry.
 */
function readableDetail(value: unknown, depth = 0): string | null {
  if (depth > 2) return null
  if (isString(value)) return value.length > 0 ? value : null
  if (Array.isArray(value)) {
    const messages = value
      .map((item) => {
        if (isString(item)) return item
        if (isObject(item)) {
          const message = item.message ?? item.msg ?? item.detail
          return isString(message) ? message : null
        }
        return null
      })
      .filter((message): message is string => message !== null && message.length > 0)
    return messages.length > 0 ? messages.join('; ') : null
  }
  if (isNonNullObject(value)) {
    if (hasProperty(value, 'message') && isString(value.message) && value.message) {
      return value.message
    }
    if (hasProperty(value, 'msg') && isString(value.msg) && value.msg) {
      return value.msg
    }
    if (hasProperty(value, 'detail')) {
      const nested = readableDetail(value.detail, depth + 1)
      if (nested) return nested
    }
    if (hasProperty(value, 'code') && isString(value.code) && value.code) {
      return value.code
    }
  }
  return null
}

export function getApiErrorStatus(error: unknown): number | null {
  if (axios.isAxiosError(error)) {
    return error.response?.status ?? null
  }
  if (isNonNullObject(error) && hasProperty(error, 'response')) {
    // SAFETY: isNonNullObject and hasProperty(response) above guarantee the optional response read is safe.
    return (error as ApiLikeError).response?.status ?? null
  }
  return null
}

/** Server responses at or above this status do not prove the request was not applied. */
const INDETERMINATE_STATUS_FLOOR = 500

/**
 * Whether an API failure leaves the operation's outcome unknown.
 *
 * A 4xx response is a definitive refusal: the server rejected the request without applying
 * it, so "nothing changed" is truthful. A 5xx, or a transport failure that never produced a
 * response (offline, timeout), may have applied the request before the response was lost, so
 * callers must not assert the operation had no effect. Retrying such a request is safe when
 * the endpoint is idempotent.
 */
export function isIndeterminateApiOutcome(error: unknown): boolean {
  const status = getApiErrorStatus(error)
  if (status !== null) {
    return status >= INDETERMINATE_STATUS_FLOOR
  }
  return isTransportFailure(error)
}

/** Whether the failure is a transport error that never received an HTTP response. */
function isTransportFailure(error: unknown): boolean {
  if (axios.isAxiosError(error)) {
    // axios throws without a response for a timeout, an aborted request, or an offline client.
    return error.response === undefined || error.response === null
  }
  if (error instanceof Error) {
    return isGenericNetworkError(error.message)
  }
  if (isNonNullObject(error) && hasProperty(error, 'message')) {
    return isString(error.message) && isGenericNetworkError(error.message)
  }
  return false
}

function getApiErrorPayloadDetail(error: unknown): JsonValue | undefined {
  if (axios.isAxiosError<ApiErrorPayload>(error)) {
    return error.response?.data?.detail
  }
  if (isNonNullObject(error) && hasProperty(error, 'response')) {
    const response = error.response
    if (isNonNullObject(response) && hasProperty(response, 'data')) {
      const data = response.data
      if (isNonNullObject(data) && hasProperty(data, 'detail')) return data.detail
    }
  }
  return undefined
}

function issueLabel(seriesName: string | null | undefined, issueNumber: string | null | undefined): string {
  const series = seriesName?.trim() || 'This issue'
  const number = issueNumber?.trim()
  return number ? `${series} #${number}` : series
}

export interface ImportConflictContext {
  seriesName?: string | null
  issueNumber?: string | null
}

/**
 * The owned thread/issue named by a structured import conflict, when the
 * server supplies it. Used to render an "Open existing thread" link from the
 * CBL Add dialog instead of only a plain conflict sentence.
 */
export interface ImportConflictTarget {
  threadId: number
  threadTitle: string
  issueId: number | null
}

/**
 * Extract the conflict targets from a 409 import response. Recognizes
 * `issue_number_conflict`, `duplicate_physical_issue` and
 * `existing_series_conflict`. The first two name one thread/issue; the series
 * conflict names every matching thread so the reader can choose one. Returns
 * an empty list for anything else so callers degrade gracefully to a plain
 * sentence.
 */
export function getImportConflictTargets(error: unknown): ImportConflictTarget[] {
  if (getApiErrorStatus(error) !== 409) return []
  const detail = getApiErrorPayloadDetail(error)
  if (!isNonNullObject(detail)) return []
  const code = hasProperty(detail, 'code') && isString(detail.code) ? detail.code : null
  if (code === 'existing_series_conflict') {
    const targets = conflictTargetsFromThreads(detail)
    if (targets.length > 0) return targets
    const target = conflictTargetFromDetail(detail)
    return target ? [target] : []
  }
  if (code === 'duplicate_physical_issue' || code === 'issue_number_conflict') {
    const target = conflictTargetFromDetail(detail)
    return target ? [target] : []
  }
  return []
}

/**
 * The single owned thread/issue named by a structured import conflict, when
 * the server supplies it. Used by callers that only need one target.
 */
export function getImportConflictTarget(error: unknown): ImportConflictTarget | null {
  return getImportConflictTargets(error)[0] ?? null
}

function conflictTargetFromDetail(detail: JsonRecord): ImportConflictTarget | null {
  const threadId =
    hasProperty(detail, 'thread_id') && isNumber(detail.thread_id) ? detail.thread_id : null
  const threadTitle =
    hasProperty(detail, 'thread_title') && isString(detail.thread_title)
      ? detail.thread_title
      : null
  const issueId =
    hasProperty(detail, 'existing_issue_id') && isNumber(detail.existing_issue_id)
      ? detail.existing_issue_id
      : null
  if (threadId !== null && threadTitle !== null) {
    return { threadId, threadTitle, issueId }
  }
  return null
}

function conflictTargetsFromThreads(detail: JsonRecord): ImportConflictTarget[] {
  if (!hasProperty(detail, 'threads') || !Array.isArray(detail.threads)) return []
  const targets: ImportConflictTarget[] = []
  for (const item of detail.threads) {
    if (!isNonNullObject(item)) continue
    const target = conflictTargetFromDetail(item)
    if (target) targets.push(target)
  }
  return targets
}

function conflictThreadTitles(detail: JsonRecord): string[] {
  const titles = conflictTargetsFromThreads(detail).map((target) => target.threadTitle)
  if (titles.length === 0 && hasProperty(detail, 'thread_title') && isString(detail.thread_title)) {
    titles.push(detail.thread_title)
  }
  return titles
}

/**
 * Translate known ComicVine import conflicts into plain language.
 *
 * Known 409 conflicts name the existing series/issue so the reader can act
 * without decoding transport text. Unknown failures keep the structured-detail
 * fallback instead of Axios' bare "Request failed with status code ..." message.
 */
export function formatImportConflictMessage(
  error: unknown,
  context: ImportConflictContext = {},
): string {
  const status = getApiErrorStatus(error)
  const detail = getApiErrorPayloadDetail(error)
  const label = issueLabel(context.seriesName, context.issueNumber)
  const series = context.seriesName?.trim() || 'this series'

  if (status === 409 && isNonNullObject(detail)) {
    const code = hasProperty(detail, 'code') && isString(detail.code) ? detail.code : null
    if (code === 'duplicate_physical_issue') {
      return `${label} is already in your ComicPile.`
    }
    if (code === 'existing_series_conflict') {
      const titles = conflictThreadTitles(detail)
      const named = titles.length > 0 ? titles.map((title) => `"${title}"`).join(', ') : series
      return `${series} already exists as ${named}. Open an existing series instead of adding a duplicate.`
    }
    if (code === 'duplicate_issue_number') {
      return `Issue ${context.issueNumber?.trim() || 'number'} is already in ${series}. Open that series instead of adding a duplicate.`
    }
    if (code === 'issue_number_conflict') {
      const number = context.issueNumber?.trim() || 'number'
      const named =
        hasProperty(detail, 'thread_title') && isString(detail.thread_title)
          ? detail.thread_title
          : series
      return `Issue ${number} is already in "${named}". Open that series instead of adding a duplicate.`
    }
    const message = readableDetail(detail)
    if (message && /already exists as issue/i.test(message)) {
      return `${label} is already in your ComicPile.`
    }
    if (message && /issue number/i.test(message) && /already/i.test(message)) {
      return `Issue ${context.issueNumber?.trim() || 'number'} is already in ${series}. Open that series instead of adding a duplicate.`
    }
  }

  if (status === 409) {
    const message = readableDetail(detail)
    if (message && /already exists as issue/i.test(message)) {
      return `${label} is already in your ComicPile.`
    }
    if (message && /issue number/i.test(message) && /already/i.test(message)) {
      return `Issue ${context.issueNumber?.trim() || 'number'} is already in ${series}. Open that series instead of adding a duplicate.`
    }
  }

  const detailMessage = readableDetail(detail)
  if (detailMessage) return detailMessage

  if (axios.isAxiosError<ApiErrorPayload>(error)) {
    if (isGenericNetworkError(error.message ?? '')) {
      return 'Network error. Please check your connection.'
    }
    if (status === 409) {
      return 'Could not add this issue to ComicPile.'
    }
  }
  if (error instanceof Error && isGenericNetworkError(error.message)) {
    return 'Network error. Please check your connection.'
  }
  if (status === 409) return 'Could not add this issue to ComicPile.'
  return getApiErrorDetail(error)
}

export function getApiErrorDetail(error: unknown): string {
  if (axios.isAxiosError<ApiErrorPayload>(error)) {
    const detail = readableDetail(error.response?.data?.detail)
    if (detail) return detail
    if (isGenericNetworkError(error.message ?? '')) {
      return 'Network error. Please check your connection.'
    }
    return error.message ?? 'Unknown error'
  }
  if (isNonNullObject(error) && hasProperty(error, 'response')) {
    // SAFETY: isNonNullObject and hasProperty(response) above guarantee reading response.data.detail is safe.
    return readableDetail((error as ApiLikeError).response?.data?.detail) ?? 'Unknown error'
  }
  if (error instanceof Error) {
    if (isGenericNetworkError(error.message)) {
      return 'Network error. Please check your connection.'
    }
    return error.message
  }
  return 'Unknown error'
}

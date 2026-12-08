import axios from 'axios'
import { isNonNullObject, isObject, hasProperty, isString, type JsonRecord } from './runtimeChecks'

export type ApiErrorPayload = { detail?: unknown }
export type ApiLikeError = { response?: { status?: number; data?: ApiErrorPayload } }

/** Structured fields of a FastAPI-style error `detail` that a caller acts on. */
export interface ApiErrorDetail {
  code: string | null
  message: string | null
  threadTitle: string | null
  issueNumber: string | null
}

/** Parsed `detail`: a rendered sentence, the structured fields, or nothing. */
export type ApiErrorDetailValue = string | ApiErrorDetail | null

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

/** Raw `detail` of an API error; external input, parsed by its caller. */
function rawApiErrorDetail(error: unknown) {
  if (axios.isAxiosError<ApiErrorPayload>(error)) {
    return error.response?.data?.detail
  }
  if (isNonNullObject(error) && hasProperty(error, 'response')) {
    // SAFETY: isNonNullObject and hasProperty(response) above guarantee the optional response read is safe.
    return (error as ApiLikeError).response?.data?.detail
  }
  return null
}

function detailString(record: JsonRecord, key: string): string | null {
  const value = record[key]
  return isString(value) && value.length > 0 ? value : null
}

/**
 * Parsed `detail` of an API error, for callers that need structured fields
 * (a conflict code, the existing row) instead of one rendered sentence.
 *
 * `detail` is a union of string, object and array shapes; only the object
 * fields the UI acts on are decoded here, so callers never handle a raw value.
 */
export function getApiErrorDetailValue(error: unknown): ApiErrorDetailValue {
  const detail = rawApiErrorDetail(error)
  if (isString(detail)) return detail
  if (isObject(detail)) {
    return {
      code: detailString(detail, 'code'),
      message: detailString(detail, 'message'),
      threadTitle: detailString(detail, 'thread_title'),
      issueNumber: detailString(detail, 'issue_number'),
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

import { defaultHttpClient, type HttpClient } from './httpClient'
import type { components } from '../generated/openapi'
import { typedOperation } from './typedOperation'
import type { RollResponse } from '../types'
import type { RollUnsnoozeResponse } from './apiTypes'
import { hasProperty, isNumber, isObject, isString } from '../utils/runtimeChecks'

/**
 * The offer request is the published RollOfferRequest payload (#6791). The
 * response is normalized to the internal `RollResponse` shape (optional
 * contract fields become explicit nulls), which now also carries the
 * authoritative landing sequence fields.
 */
type RollOfferPayload = components['schemas']['RollOfferRequest']

type RollOfferResponse = RollResponse & {
  snoozed_thread_id?: number | null
  snoozed_thread_ids?: number[] | null
}

/** Normalize a published `RollOfferResponse` to the internal `RollOfferResponse`. */
function normalizeOfferResponse(
  raw: components['schemas']['RollOfferResponse'],
): RollOfferResponse {
  return {
    ...raw,
    issue_id: raw.issue_id ?? null,
    issue_number: raw.issue_number ?? null,
    next_issue_id: raw.next_issue_id ?? null,
    next_issue_number: raw.next_issue_number ?? null,
    total_issues: raw.total_issues ?? null,
    reading_progress: raw.reading_progress ?? null,
    explanation: raw.explanation ?? null,
    last_rolled_result: raw.last_rolled_result ?? null,
    snoozed_thread_id: raw.snoozed_thread_id ?? null,
    snoozed_thread_ids: raw.snoozed_thread_ids ?? null,
    result_view: raw.result_view ?? null,
  }
}

type PendingOffer = { key: string; expectedPendingThreadId?: number }

const SNOOZE_COOKIE = 'comicpile_roll_snoozes'
const PENDING_OFFER_KEY = 'comicpile:roll:pending-offer'
const PENDING_RESET_KEY = 'comicpile:roll:pending-reset'
const MAX_ROLL_SNOOZES = 200
const SNOOZE_COOKIE_PATTERN = /^\[\d{1,10}(,\d{1,10}){0,199}\]$/
const OFFER_KEY_PATTERN = /^roll-offer-[0-9a-f]{32}$/

function newCommandKey(): string {
  const bytes = new Uint8Array(16)
  globalThis.crypto.getRandomValues(bytes)
  return `roll-${Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('')}`
}

function newOfferKey(): string {
  const bytes = new Uint8Array(16)
  globalThis.crypto.getRandomValues(bytes)
  return `roll-offer-${Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('')}`
}

function browserTimeZone(): string | undefined {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || undefined
  } catch {
    return undefined
  }
}

function nextMidnight(): Date {
  const midnight = new Date()
  midnight.setHours(24, 0, 0, 0)
  return midnight
}

function nextMidnightMaxAge(): number {
  const midnight = nextMidnight()
  return Math.max(0, Math.floor((midnight.getTime() - Date.now()) / 1000))
}

function readPendingResetKey(): string | null {
  try {
    const raw = globalThis.sessionStorage?.getItem(PENDING_RESET_KEY)
    return raw && /^roll-[0-9a-f]{32}$/.test(raw) ? raw : null
  } catch {
    return null
  }
}

function writePendingResetKey(key: string): void {
  try {
    globalThis.sessionStorage?.setItem(PENDING_RESET_KEY, key)
  } catch {
    // In-memory retry safety remains for this page instance.
  }
}

function clearPendingResetKey(key: string): void {
  try {
    if (readPendingResetKey() === key) {
      globalThis.sessionStorage?.removeItem(PENDING_RESET_KEY)
    }
  } catch {
    // The in-memory key is still cleared after a confirmed response.
  }
}

function readPendingOfferKey(): PendingOffer | null {
  try {
    const raw = globalThis.sessionStorage?.getItem(PENDING_OFFER_KEY)
    if (!raw) return null
    if (OFFER_KEY_PATTERN.test(raw)) return { key: raw }

    try {
      const parsed: unknown = JSON.parse(raw)
      if (!isObject(parsed) || !hasProperty(parsed, 'key')) return null

      const key = parsed.key
      if (!isString(key) || !OFFER_KEY_PATTERN.test(key)) return null
      if (!hasProperty(parsed, 'expectedPendingThreadId')) return { key }

      const expectedPendingThreadId = parsed.expectedPendingThreadId
      if (
        !isNumber(expectedPendingThreadId) ||
        !Number.isSafeInteger(expectedPendingThreadId) ||
        expectedPendingThreadId <= 0
      ) {
        return null
      }
      return { key, expectedPendingThreadId }
    } catch {
      // ignore parse errors
    }
    return null
  } catch {
    return null
  }
}

function writePendingOfferKey(pending: PendingOffer): void {
  try {
    globalThis.sessionStorage?.setItem(PENDING_OFFER_KEY, JSON.stringify(pending))
  } catch {
    // In-memory retry safety remains for this page instance.
  }
}

function clearPendingOfferKey(key: string): void {
  try {
    const pending = readPendingOfferKey()
    if (pending?.key === key) {
      globalThis.sessionStorage?.removeItem(PENDING_OFFER_KEY)
    }
  } catch {
    // The in-memory key is still cleared after a confirmed response.
  }
}

type PendingManualDie = { die: number; key: string }
const PENDING_MANUAL_DIE_KEY = 'comicpile:roll:pending-manual-die'

// Session storage survives a refresh in this browser tab, but is not an
// authorization source. The server checks the bearer and scopes keys by user.
function readPendingManualDie(): PendingManualDie | null {
  try {
    const raw = globalThis.sessionStorage?.getItem(PENDING_MANUAL_DIE_KEY)
    // Parse the complete storage record, not individual untrusted fields.
    const match = raw?.match(/^(2|4|6|8|10|12|20):(roll-[0-9a-f]{32})$/)
    if (!match) return null
    const die = Number(match[1])
    const key = match[2]
    if (key) return { die, key }
  } catch {
    // Private browsing and storage restrictions should not disable Roll.
  }
  return null
}

function writePendingManualDie(attempt: PendingManualDie): void {
  try {
    globalThis.sessionStorage?.setItem(PENDING_MANUAL_DIE_KEY, `${attempt.die}:${attempt.key}`)
  } catch {
    // Retain in-memory retry safety when browser storage is unavailable.
  }
}

function clearPendingManualDie(key: string): void {
  try {
    if (readPendingManualDie()?.key === key) {
      globalThis.sessionStorage?.removeItem(PENDING_MANUAL_DIE_KEY)
    }
  } catch {
    // In-memory state is still cleared after a confirmed response.
  }
}

/**
 * Build the Roll API with an idempotency receipt held across ambiguous
 * network failures. A different die is a new intent; a retry of the same
 * unanswered intent reuses its original key. Successful responses clear it.
 */
export function createRollApi(client: HttpClient) {
  let unresolvedManual: PendingManualDie | null = readPendingManualDie()
  let unresolvedOffer: PendingOffer | null = readPendingOfferKey()
  let unresolvedResetKey: string | null = readPendingResetKey()

  const offer = async (expectedPendingThreadId?: number): Promise<RollOfferResponse> => {
    const existing = unresolvedOffer
    let key: string
    if (existing && existing.key && existing.expectedPendingThreadId === expectedPendingThreadId) {
      key = existing.key
    } else {
      key = newOfferKey()
    }
    unresolvedOffer = { key, expectedPendingThreadId }
    writePendingOfferKey(unresolvedOffer)
    const payload: RollOfferPayload = {
      timezone: browserTimeZone(),
      snoozed_thread_ids: readRollSnoozes(),
      idempotency_key: key,
    }
    if (expectedPendingThreadId !== undefined) {
      payload.expected_pending_thread_id = expectedPendingThreadId
    }
    // `typedOperation` owns the offer URL, method and body contract; the
    // response is the authoritative sequence shape (#6791).
    const response = normalizeOfferResponse(
      await typedOperation(client, 'post', '/api/v2/roll/offer', { body: payload }),
    )
    if (unresolvedOffer?.key === key) unresolvedOffer = null
    clearPendingOfferKey(key)
    if (response.snoozed_thread_ids != null) {
      writeRollSnoozes(response.snoozed_thread_ids)
    } else if (response.snoozed_thread_id) {
      writeRollSnoozes([...readRollSnoozes(), response.snoozed_thread_id])
    }
    return response
  }

  return {
    isTemporarilySnoozed: (threadId: number): boolean =>
      readRollSnoozes().includes(threadId),
    unsnoozeTemporary: (threadId: number): void => {
      writeRollSnoozes(readRollSnoozes().filter((id) => id !== threadId))
    },
    roll: offer,
    reroll: offer,
    unsnooze: async (threadId: number): Promise<RollUnsnoozeResponse> => {
      // The reply's pool is built from the snooze list sent here, minus the
      // thread being restored (#7513).
      const snoozes = readRollSnoozes()
      const body = { thread_id: threadId }
      const response = await typedOperation(
        client,
        'post',
        '/api/v2/roll/unsnooze',
        snoozes.length > 0 ? { body, query: { snoozed: snoozes.join(',') } } : { body },
      )
      // Clear the browser snooze cookie since the server has unsnoozed
      writeRollSnoozes(readRollSnoozes().filter((id) => id !== threadId))
      return response
    },
    setDie: async (die: number): Promise<void> => {
      const key = unresolvedManual?.die === die ? unresolvedManual.key : newCommandKey()
      unresolvedManual = { die, key }
      writePendingManualDie(unresolvedManual)
      await typedOperation(client, 'post', '/api/v2/roll/dice-command', {
        body: { kind: 'manual_select', die, idempotency_key: key },
      })
      if (unresolvedManual?.key === key) unresolvedManual = null
      clearPendingManualDie(key)
    },
    reset: async () => {
      const key = unresolvedResetKey ?? newCommandKey()
      unresolvedResetKey = key
      writePendingResetKey(key)
      const response = await typedOperation(client, 'post', '/api/v2/roll/reset', {
        body: { idempotency_key: key },
      })
      if (unresolvedResetKey === key) unresolvedResetKey = null
      clearPendingResetKey(key)
      // Reset Dice clears this browser's temporary snoozes by definition.
      writeRollSnoozes([])
      // A reset discards the pre-reset intent: never replay an unanswered
      // offer or manual-die key against the fresh state.
      unresolvedOffer = null
      unresolvedManual = null
      try {
        globalThis.sessionStorage?.removeItem(PENDING_OFFER_KEY)
        globalThis.sessionStorage?.removeItem(PENDING_MANUAL_DIE_KEY)
      } catch {
        // The in-memory keys above are still cleared.
      }
      return response
    },
  }
}

export const rollApi = createRollApi(defaultHttpClient())

/**
 * Read the current browser snooze cookie.
 */
export function readRollSnoozes(): number[] {
  try {
    const raw = globalThis.document?.cookie
      ?.split('; ')
      .find((entry) => entry.startsWith(`${SNOOZE_COOKIE}=`))
      ?.slice(SNOOZE_COOKIE.length + 1)
    if (!raw) return []
    const decoded = decodeURIComponent(raw)
    if (!SNOOZE_COOKIE_PATTERN.test(decoded)) return []
    return decoded
      .slice(1, -1)
      .split(',')
      .map((value) => Number(value))
  } catch {
    return []
  }
}

/**
 * Write the browser snooze cookie.
 */
export function writeRollSnoozes(ids: number[]): void {
  try {
    const bounded = Array.from(
      new Set(ids.filter((id) => Number.isSafeInteger(id) && id > 0)),
    ).slice(-MAX_ROLL_SNOOZES)
    const maxAge = nextMidnightMaxAge()
    globalThis.document.cookie = `${SNOOZE_COOKIE}=${encodeURIComponent(
      JSON.stringify(bounded),
    )}; expires=${nextMidnight().toUTCString()}; Max-Age=${maxAge}; path=/; SameSite=Lax`
  } catch {
    // A blocked cookie must not disable Roll; the server still snoozes pending.
  }
}

/**
 * Remove a thread ID from the browser snooze cookie.
 */
export function removeRollSnooze(threadId: number): void {
  const current = readRollSnoozes()
  const filtered = current.filter((id) => id !== threadId)
  writeRollSnoozes(filtered)
}

/**
 * Add a thread ID to the browser snooze cookie, keeping existing snoozes.
 */
export function addRollSnooze(threadId: number): void {
  writeRollSnoozes([...readRollSnoozes(), threadId])
}

/** Saved reader-owned Roll tag filters (`GET/PUT /v2/roll/tagFilters`, #6510). */
export type RollTagFiltersResponse = components['schemas']['RollTagFiltersResponse']

/** Whether one matching include tag is enough (`any`) or every one must match (`all`). */
export type RollTagIncludeMode = 'any' | 'all'

/** The full replacement a Roll tag filter save writes. */
export interface RollTagFiltersUpdate {
  include_tag_ids: number[]
  exclude_tag_ids: number[]
  include_mode: RollTagIncludeMode
}

/** Roll tag filter service; the Rust handler's contract types URL and body (#6758). */
export function createRollTagFiltersApi(client: HttpClient) {
  return {
    get: (): Promise<RollTagFiltersResponse> =>
      typedOperation(client, 'get', '/api/v2/roll/tagFilters', {}),
    save: (update: RollTagFiltersUpdate): Promise<RollTagFiltersResponse> => {
      const snoozed = readRollSnoozes().join(',')
      return typedOperation(client, 'put', '/api/v2/roll/tagFilters', snoozed ? { body: update, query: { snoozed } } : { body: update })
    },
  }
}

export const rollTagFiltersApi = createRollTagFiltersApi(defaultHttpClient())

import { useCallback, useSyncExternalStore } from 'react'
import type { RollResponse } from '../types'
import { isNonEmptyString, isNumber, isObject, isString, type JsonRecord, type JsonValue } from '../utils/runtimeChecks'

/**
 * Browser-owned Roll pending selection (#6493).
 *
 * The exact issue the reader rolled is kept in localStorage, partitioned by
 * the signed-in user's id, instead of being read back from the server-owned
 * Bootstrap pending pointer on every render. The record is seeded from the
 * successful `POST /v2/roll/offer` response, restored after a reload, and
 * synced to other tabs through the `storage` event plus a BroadcastChannel.
 *
 * Lifetime rules (owner-settled in #4350 step 1):
 * - cleared only by a successful read/rating of that exact issue, a
 *   successful snooze of its series, an explicit cancel, Reset, or the next
 *   sign-in, which discards every partition (#7628);
 * - a failed request keeps it, and a successful read of an unrelated issue
 *   keeps it;
 * - partitioned by user id, so an account switch (or logout, where the id
 *   becomes unknown) never surfaces another reader's selection.
 */

export type RollPendingUserId = number | string | null | undefined

/** Partition used only before any signed-in user id is known. */
const ANONYMOUS_USER_KEY = 'anonymous'

const STORAGE_KEY_PREFIX = 'comicpile:roll-pending-selection:'
const BROADCAST_CHANNEL_NAME = 'comicpile-roll-pending-selection'

/** Same-tab change event; the `storage` event never fires in the tab that wrote. */
export const ROLL_PENDING_SELECTION_CHANGED_EVENT = 'comicpile:roll-pending-selection-changed'

export interface RollPendingSelection {
  /** Undefined on legacy selections, which already opened the rating screen. */
  reading?: boolean
  /** False until the die was shown landing on this pick (#7932). */
  seen?: boolean
  userId: string
  threadId: number
  issueId: number | null
  title: string
  result: number | null
  /** Die size the stored result came from; null for a legacy record (#7626). */
  dieSize: number | null
  issuesRemaining: number
  queuePosition: number
  totalIssues: number | null
  readingProgress: string | null
  issueNumber: string | null
  issueNumberAlias: string | null
  providerIssueNumber: string | null
  nextIssueId: number | null
  nextIssueNumber: string | null
  explanation: string | null
}

export interface RollPendingSelectionInput {
  reading?: boolean
  seen?: boolean
  threadId: number
  issueId?: number | null
  title: string
  result?: number | null
  /** Die size paired with `result`, from the same offer (#7626). */
  dieSize?: number | null
  issuesRemaining?: number
  queuePosition?: number
  totalIssues?: number | null
  readingProgress?: string | null
  issueNumber?: string | null
  issueNumberAlias?: string | null
  providerIssueNumber?: string | null
  nextIssueId?: number | null
  nextIssueNumber?: string | null
  explanation?: string | null
}

/**
 * The offer fields a pending selection is seeded from. A structural subset
 * of `RollResponse` so restored-unsnooze responses (which omit the snoozed
 * count) seed through the same path.
 */
export type RollOfferSelectionSource = Pick<
  RollResponse,
  | 'thread_id' | 'title' | 'result' | 'die_size' | 'issues_remaining' | 'queue_position'
  | 'total_issues' | 'reading_progress' | 'issue_id' | 'issue_number'
  | 'next_issue_id' | 'next_issue_number' | 'explanation'
>

interface RollPendingSelectionController {
  /** The normalized partition key this controller reads and writes. */
  userId: string
  selection: RollPendingSelection | null
  /** Seed (or replace) the selection from a successful offer response. */
  seedFromOffer: (response: RollOfferSelectionSource) => RollPendingSelection | null
  /** Explicit clear: cancel rating or Reset Dice. */
  clear: () => void
  /** Clear only when the completed issue is the exact pending issue. */
  clearForIssue: (issueId: number) => boolean
  /** Clear only when the snoozed series is the pending series. */
  clearForThread: (threadId: number) => boolean
  /** The die was shown landing on this pick. */
  markSeen: () => void
  /** Fresh read from storage (post-await callers must not trust a stale snapshot). */
  read: () => RollPendingSelection | null
}

function normalizeUserKey(userId: RollPendingUserId): string {
  if (isNumber(userId) && Number.isSafeInteger(userId) && userId > 0) {
    return String(userId)
  }
  if (isNonEmptyString(userId)) return userId.trim()
  return ANONYMOUS_USER_KEY
}

export function rollPendingSelectionStorageKey(userId: RollPendingUserId): string {
  return `${STORAGE_KEY_PREFIX}${normalizeUserKey(userId)}`
}

function isSafeNonNegativeInteger(value: unknown): value is number {
  return isNumber(value) && Number.isSafeInteger(value) && value >= 0
}

/** Stored records and offer inputs only ever carry JSON values. */
function isSafePositiveInteger(value: JsonValue): value is number {
  return isNumber(value) && Number.isSafeInteger(value) && value > 0
}

function nullableSafeInteger(value: unknown): number | null | undefined {
  if (value === null || value === undefined) return null
  return isSafeNonNegativeInteger(value) ? value : undefined
}

function nullableString(value: unknown): string | null | undefined {
  if (value === null || value === undefined) return null
  return isString(value) ? value : undefined
}

/** In-memory mirror used only when localStorage is unavailable (private mode). */
const memoryFallback = new Map<string, string>()
/** Parsed-selection cache so `useSyncExternalStore` snapshots stay referentially stable. */
const snapshotCache = new Map<string, { raw: string | null; selection: RollPendingSelection | null }>()

function readRaw(key: string): string | null {
  try {
    return globalThis.localStorage?.getItem(key) ?? memoryFallback.get(key) ?? null
  } catch {
    return memoryFallback.get(key) ?? null
  }
}

function writeRaw(key: string, raw: string | null): void {
  memoryFallback.delete(key)
  try {
    if (raw === null) globalThis.localStorage?.removeItem(key)
    else globalThis.localStorage?.setItem(key, raw)
  } catch {
    if (raw !== null) memoryFallback.set(key, raw)
  }
}

function parseSelection(raw: string | null, userKey: string): RollPendingSelection | null {
  if (!raw) return null
  let parsed: unknown
  try {
    parsed = JSON.parse(raw)
  } catch {
    return null
  }
  // Decode the external JSON payload once, at the storage boundary, before
  // branching on any of its domain values.
  if (!isObject(parsed)) return null
  const record: JsonRecord = parsed
  // The partition key and the embedded id must agree; a mismatch is another
  // reader's record and must never surface for this user.
  if (record.userId !== undefined && record.userId !== userKey) return null
  const threadId = record.threadId
  const issueId = nullableSafeInteger(record.issueId)
  const storedResult = nullableSafeInteger(record.result)
  // Die faces are one-based. The unsnooze response reports 0 for "no roll
  // result"; stored that way it would render as the manual-pick tombstone
  // ("Picked manually"), which it is not (#7628).
  const result = storedResult === 0 ? null : storedResult
  // Absent on records written before the die was stored with the result; a
  // legacy record still restores, it just makes no die claim (#7626).
  const dieSize = nullableSafeInteger(record.dieSize)
  const totalIssues = nullableSafeInteger(record.totalIssues)
  const nextIssueId = nullableSafeInteger(record.nextIssueId)
  if (!isSafePositiveInteger(threadId)) return null
  if (issueId === undefined || result === undefined || dieSize === undefined || totalIssues === undefined || nextIssueId === undefined) {
    return null
  }
  // A stored die must be a real positive size; a corrupted 0 is not "d0".
  if (dieSize !== null && !isSafePositiveInteger(dieSize)) return null
  const title = record.title
  if (!isNonEmptyString(title)) return null
  const issuesRemaining = record.issuesRemaining
  const queuePosition = record.queuePosition
  if (!isSafeNonNegativeInteger(issuesRemaining) || !isSafeNonNegativeInteger(queuePosition)) return null
  const readingProgress = nullableString(record.readingProgress)
  const issueNumber = nullableString(record.issueNumber)
  const issueNumberAlias = nullableString(record.issueNumberAlias)
  const providerIssueNumber = nullableString(record.providerIssueNumber)
  const nextIssueNumber = nullableString(record.nextIssueNumber)
  const explanation = nullableString(record.explanation)
  if (
    readingProgress === undefined || issueNumber === undefined || issueNumberAlias === undefined
    || providerIssueNumber === undefined || nextIssueNumber === undefined || explanation === undefined
  ) {
    return null
  }
  return {
    userId: userKey,
    reading: record.reading !== false,
    seen: record.seen !== false,
    threadId,
    issueId,
    title,
    result,
    dieSize,
    issuesRemaining,
    queuePosition,
    totalIssues,
    readingProgress,
    issueNumber,
    issueNumberAlias,
    providerIssueNumber,
    nextIssueId,
    nextIssueNumber,
    explanation,
  }
}

function readSelectionForKey(key: string): RollPendingSelection | null {
  const userKey = key.slice(STORAGE_KEY_PREFIX.length)
  const raw = readRaw(key)
  const cached = snapshotCache.get(key)
  if (cached && cached.raw === raw) return cached.selection
  const selection = parseSelection(raw, userKey)
  snapshotCache.set(key, { raw, selection })
  return selection
}

export function readRollPendingSelection(userId: RollPendingUserId): RollPendingSelection | null {
  return readSelectionForKey(rollPendingSelectionStorageKey(userId))
}

let broadcastChannel: BroadcastChannel | null | undefined

function getBroadcastChannel(): BroadcastChannel | null {
  if (broadcastChannel !== undefined) return broadcastChannel
  try {
    broadcastChannel = typeof BroadcastChannel !== 'undefined' ? new BroadcastChannel(BROADCAST_CHANNEL_NAME) : null
  } catch {
    broadcastChannel = null
  }
  return broadcastChannel
}

function notifyChange(userKey: string): void {
  const key = `${STORAGE_KEY_PREFIX}${userKey}`
  snapshotCache.delete(key)
  try {
    globalThis.dispatchEvent(new CustomEvent(ROLL_PENDING_SELECTION_CHANGED_EVENT, { detail: { userId: userKey } }))
  } catch {
    // A non-DOM environment still keeps the storage record authoritative.
  }
  try {
    getBroadcastChannel()?.postMessage({ userId: userKey })
  } catch {
    // Cross-tab sync is best-effort; the storage event still delivers in real browsers.
  }
}

export function writeRollPendingSelection(
  userId: RollPendingUserId,
  input: RollPendingSelectionInput,
): RollPendingSelection | null {
  if (!isSafePositiveInteger(input.threadId) || !isNonEmptyString(input.title)) {
    return null
  }
  const userKey = normalizeUserKey(userId)
  const selection: RollPendingSelection = {
    userId: userKey,
    threadId: input.threadId,
    reading: input.reading ?? true,
    seen: input.seen ?? true,
    issueId: input.issueId ?? null,
    title: input.title,
    result: input.result ?? null,
    dieSize: input.dieSize ?? null,
    issuesRemaining: input.issuesRemaining ?? 0,
    queuePosition: input.queuePosition ?? 0,
    totalIssues: input.totalIssues ?? null,
    readingProgress: input.readingProgress ?? null,
    issueNumber: input.issueNumber ?? null,
    issueNumberAlias: input.issueNumberAlias ?? null,
    providerIssueNumber: input.providerIssueNumber ?? null,
    nextIssueId: input.nextIssueId ?? null,
    nextIssueNumber: input.nextIssueNumber ?? null,
    explanation: input.explanation ?? null,
  }
  writeRaw(rollPendingSelectionStorageKey(userKey), JSON.stringify(selection))
  snapshotCache.delete(rollPendingSelectionStorageKey(userKey))
  notifyChange(userKey)
  return selection
}

/** Read it is a browser-owned transition, not an issue read or a rating.
 * A tab displaying a superseded offer must not change its replacement. */
export function beginReadingOffer(userId: RollPendingUserId, threadId: number, issueId: number | null): boolean {
  const current = readRollPendingSelection(userId)
  if (!current || current.threadId !== threadId || current.issueId !== issueId) return false
  writeRollPendingSelection(userId, { ...current, reading: true })
  return true
}

/** The reader has seen the die land on the pending pick. */
export function markRollPendingSelectionSeen(userId: RollPendingUserId): void {
  const current = readRollPendingSelection(userId)
  if (current?.seen === false) writeRollPendingSelection(userId, { ...current, seen: true })
}

/** Seed the selection from a successful `POST /v2/roll/offer` response. */
export function writeRollPendingSelectionFromOffer(
  userId: RollPendingUserId,
  response: RollOfferSelectionSource,
): RollPendingSelection | null {
  return writeRollPendingSelection(userId, {
    threadId: response.thread_id,
    reading: false,
    seen: false,
    issueId: response.issue_id ?? null,
    title: response.title,
    // A die face is one-based; 0 is the unsnooze response's "no roll result"
    // marker, never a face. Persisting it would render as a manual pick.
    result: response.result != null && response.result > 0 ? response.result : null,
    dieSize: response.die_size ?? null,
    issuesRemaining: response.issues_remaining ?? 0,
    queuePosition: response.queue_position ?? 0,
    totalIssues: response.total_issues ?? null,
    readingProgress: response.reading_progress ?? null,
    issueNumber: response.issue_number ?? null,
    nextIssueId: response.next_issue_id ?? null,
    nextIssueNumber: response.next_issue_number ?? null,
    explanation: response.explanation ?? null,
  })
}

export function clearRollPendingSelection(userId: RollPendingUserId): void {
  const userKey = normalizeUserKey(userId)
  writeRaw(rollPendingSelectionStorageKey(userKey), null)
  notifyChange(userKey)
}

/**
 * Clear the selection only when `issueId` is the exact pending issue. A
 * successful read/rating of any other issue (a direct manual read) keeps it.
 */
export function clearRollPendingSelectionForIssue(userId: RollPendingUserId, issueId: number): boolean {
  const current = readRollPendingSelection(userId)
  if (!current || current.issueId !== issueId) return false
  clearRollPendingSelection(userId)
  return true
}

/** Clear the selection only when `threadId` is the pending series (snooze). */
export function clearRollPendingSelectionForThread(userId: RollPendingUserId, threadId: number): boolean {
  const current = readRollPendingSelection(userId)
  if (!current || current.threadId !== threadId) return false
  clearRollPendingSelection(userId)
  return true
}

/**
 * Discard every browser-owned pending selection at a sign-in boundary (#7628).
 *
 * A pending selection may survive reloads for the reader who created it, but a
 * new sign-in must start from the server's current offer instead of restoring
 * a pick persisted by an earlier session (for example a series restored by an
 * unsnooze after a Roll Again had already superseded it). Every partition is
 * removed, so a previous identity's record can never surface under the new
 * one either.
 */
export function clearRollPendingSelectionsOnSignIn(): void {
  const keys = new Set<string>()
  for (const key of memoryFallback.keys()) {
    if (key.startsWith(STORAGE_KEY_PREFIX)) keys.add(key)
  }
  try {
    const storage = globalThis.localStorage
    for (let index = 0; storage && index < storage.length; index += 1) {
      const key = storage.key(index)
      if (key?.startsWith(STORAGE_KEY_PREFIX)) keys.add(key)
    }
  } catch {
    // Storage unavailable: the in-memory mirror collected above still clears.
  }
  for (const key of keys) {
    writeRaw(key, null)
    snapshotCache.delete(key)
    notifyChange(key.slice(STORAGE_KEY_PREFIX.length))
  }
}

/** Decode the detail of the same-tab event emitted by `notifyChange`. */
function customEventDetail(event: Event): JsonRecord | null {
  // SAFETY: this listener is registered only for ROLL_PENDING_SELECTION_CHANGED_EVENT,
  // whose detail is always the { userId: string } object written by notifyChange.
  const detail = (event as CustomEvent<unknown>).detail
  return isObject(detail) ? detail : null
}

function subscribeToRollPendingSelection(userId: RollPendingUserId, onStoreChange: () => void): () => void {
  const userKey = normalizeUserKey(userId)
  const key = rollPendingSelectionStorageKey(userKey)

  const handleCustomEvent = (event: Event) => {
    const detail = customEventDetail(event)
    if (!detail || detail.userId === userKey) onStoreChange()
  }
  const handleStorage = (event: StorageEvent) => {
    // `key === null` means another tab cleared all of localStorage.
    if (event.key === null || event.key === key) onStoreChange()
  }
  const channel = getBroadcastChannel()
  const handleBroadcast = (event: MessageEvent<{ userId?: unknown }>) => {
    if (!event.data || event.data.userId === userKey) onStoreChange()
  }

  globalThis.addEventListener?.(ROLL_PENDING_SELECTION_CHANGED_EVENT, handleCustomEvent)
  globalThis.addEventListener?.('storage', handleStorage)
  channel?.addEventListener?.('message', handleBroadcast)
  return () => {
    globalThis.removeEventListener?.(ROLL_PENDING_SELECTION_CHANGED_EVENT, handleCustomEvent)
    globalThis.removeEventListener?.('storage', handleStorage)
    channel?.removeEventListener?.('message', handleBroadcast)
  }
}

/**
 * Reactive pending selection for one signed-in user. Re-reads the partition
 * when the user id changes, so switching accounts never leaks a selection.
 */
export function useRollPendingSelection(userId: RollPendingUserId): RollPendingSelection | null {
  const subscribe = useCallback(
    (onStoreChange: () => void) => subscribeToRollPendingSelection(userId, onStoreChange),
    [userId],
  )
  const getSnapshot = useCallback(() => readRollPendingSelection(userId), [userId])
  return useSyncExternalStore(subscribe, getSnapshot, () => null)
}

/** Page-level controller: the reactive selection plus user-bound mutations. */
export function useRollPendingSelectionController(userId: RollPendingUserId): RollPendingSelectionController {
  const userKey = normalizeUserKey(userId)
  const selection = useRollPendingSelection(userId)
  const seedFromOffer = useCallback(
    (response: RollOfferSelectionSource) => writeRollPendingSelectionFromOffer(userId, response),
    [userId],
  )
  const clear = useCallback(() => clearRollPendingSelection(userId), [userId])
  const clearForIssue = useCallback(
    (issueId: number) => clearRollPendingSelectionForIssue(userId, issueId),
    [userId],
  )
  const clearForThread = useCallback(
    (threadId: number) => clearRollPendingSelectionForThread(userId, threadId),
    [userId],
  )
  const markSeen = useCallback(() => markRollPendingSelectionSeen(userId), [userId])
  const read = useCallback(() => readRollPendingSelection(userId), [userId])
  return { userId: userKey, selection, seedFromOffer, clear, clearForIssue, clearForThread, markSeen, read }
}

export type { RollPendingSelectionController }

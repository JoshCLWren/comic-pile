import { useContext, useSyncExternalStore } from 'react'
import { AuthContext } from '../contexts/AuthContext'
import { hasProperty, isNumber, isObject, isString } from '../utils/runtimeChecks'

/**
 * Browser-owned Roll pending selection (#6493, parent #4350).
 *
 * The exact offered issue is persisted in browser storage keyed by the
 * signed-in user id, so a reload restores the same pending read and a second
 * tab sees it through the `storage` event, while an account switch can never
 * leak one reader's selection to another. This replaces the retired
 * server-owned pending pointer: the browser is the only owner, and the
 * selection is cleared only on a successful read/rating of that exact issue
 * or on an explicit Reset. A failed request keeps it; a direct read of an
 * unrelated issue keeps it.
 */
export interface RollPendingSelection {
  threadId: number
  issueId: number | null
  title: string | null
  issueNumber: string | null
  nextIssueId: number | null
  nextIssueNumber: string | null
  /** Die face the offer landed on, when known. */
  result: number | null
  issuesRemaining: number | null
  queuePosition: number | null
  totalIssues: number | null
  readingProgress: string | null
}

/** Shape of the `POST /v2/roll/offer` response fields used to seed a selection. */
export interface RollOfferSelectionSource {
  thread_id: number | null
  title?: string | null
  issue_id?: number | null
  issue_number?: string | null
  next_issue_id?: number | null
  next_issue_number?: string | null
  result?: number | null
  issues_remaining?: number | null
  queue_position?: number | null
  total_issues?: number | null
  reading_progress?: string | null
}

const STORAGE_PREFIX = 'comicpile:roll-pending-selection:'
const ANONYMOUS_USER_KEY = 'anonymous'
const CHANGED_EVENT = 'comic-pile:roll-pending-selection-changed'

export type RollPendingUserKey = number | string | null | undefined

function userKeyFor(userId: RollPendingUserKey): string {
  if (userId == null || userId === '') return ANONYMOUS_USER_KEY
  return String(userId)
}

export function rollPendingSelectionStorageKey(userId: RollPendingUserKey): string {
  return `${STORAGE_PREFIX}${userKeyFor(userId)}`
}

function positiveIntOrNull(value: unknown): number | null {
  return isNumber(value) && Number.isSafeInteger(value) && value > 0 ? value : null
}

function intOrNull(value: unknown): number | null {
  return isNumber(value) && Number.isSafeInteger(value) ? value : null
}

function stringOrNull(value: unknown): string | null {
  return isString(value) ? value : null
}

/** Parse one stored selection; malformed or foreign payloads read as no selection. */
export function parseRollPendingSelection(raw: string | null): RollPendingSelection | null {
  if (!raw) return null
  try {
    const parsed: unknown = JSON.parse(raw)
    if (!isObject(parsed) || !hasProperty(parsed, 'threadId')) return null
    const threadId = positiveIntOrNull(parsed.threadId)
    if (threadId == null) return null
    return {
      threadId,
      issueId: positiveIntOrNull(parsed.issueId),
      title: stringOrNull(parsed.title),
      issueNumber: stringOrNull(parsed.issueNumber),
      nextIssueId: positiveIntOrNull(parsed.nextIssueId),
      nextIssueNumber: stringOrNull(parsed.nextIssueNumber),
      result: intOrNull(parsed.result),
      issuesRemaining: intOrNull(parsed.issuesRemaining),
      queuePosition: intOrNull(parsed.queuePosition),
      totalIssues: intOrNull(parsed.totalIssues),
      readingProgress: stringOrNull(parsed.readingProgress),
    }
  } catch {
    return null
  }
}

function storage(): Storage | null {
  try {
    return globalThis.localStorage ?? null
  } catch {
    return null
  }
}

/** In-memory fallback for storage-blocked contexts (private browsing, tests). */
let memorySelection: { key: string; raw: string } | null = null

function readRaw(key: string): string | null {
  const store = storage()
  if (store) {
    try {
      const raw = store.getItem(key)
      if (raw != null) return raw
    } catch {
      // Fall through to the in-memory copy.
    }
  }
  return memorySelection?.key === key ? memorySelection.raw : null
}

function writeRaw(key: string, raw: string | null): void {
  memorySelection = raw == null ? null : { key, raw }
  const store = storage()
  if (store) {
    try {
      if (raw == null) store.removeItem(key)
      else store.setItem(key, raw)
    } catch {
      // The in-memory copy above still carries this tab.
    }
  }
  notifyChanged(key)
}

const listeners = new Set<(key: string) => void>()

function notifyChanged(key: string): void {
  for (const listener of listeners) listener(key)
  try {
    globalThis.dispatchEvent(new CustomEvent(CHANGED_EVENT, { detail: key }))
  } catch {
    // Non-DOM environments have no same-tab event bus to notify.
  }
}

/** Read the pending selection persisted for one signed-in user. */
export function readRollPendingSelection(userId: RollPendingUserKey): RollPendingSelection | null {
  return parseRollPendingSelection(readRaw(rollPendingSelectionStorageKey(userId)))
}

/** Persist the exact offered selection for one signed-in user. */
export function writeRollPendingSelection(
  userId: RollPendingUserKey,
  selection: RollPendingSelection,
): void {
  writeRaw(rollPendingSelectionStorageKey(userId), JSON.stringify(selection))
}

/**
 * Seed the browser-owned selection from a `POST /v2/roll/offer` response.
 * A null thread (empty pool) writes no selection.
 */
export function seedRollPendingSelectionFromOffer(
  userId: RollPendingUserKey,
  offer: RollOfferSelectionSource,
): RollPendingSelection | null {
  const threadId = positiveIntOrNull(offer.thread_id)
  if (threadId == null) return null
  const selection: RollPendingSelection = {
    threadId,
    issueId: positiveIntOrNull(offer.issue_id),
    title: stringOrNull(offer.title),
    issueNumber: stringOrNull(offer.issue_number),
    nextIssueId: positiveIntOrNull(offer.next_issue_id),
    nextIssueNumber: stringOrNull(offer.next_issue_number),
    result: intOrNull(offer.result),
    issuesRemaining: intOrNull(offer.issues_remaining),
    queuePosition: intOrNull(offer.queue_position),
    totalIssues: intOrNull(offer.total_issues),
    readingProgress: stringOrNull(offer.reading_progress),
  }
  writeRollPendingSelection(userId, selection)
  return selection
}

export interface RollPendingClearExpectation {
  threadId?: number | null
  issueId?: number | null
}

/**
 * Clear the selection, but only when it still names the expected thread (and,
 * when an issue expectation is given, that exact issue). A successful read or
 * rating of an unrelated issue therefore never clears another pending offer,
 * and a stale clear cannot erase a newer offer seeded in the meantime.
 */
export function clearRollPendingSelection(
  userId: RollPendingUserKey,
  expected?: RollPendingClearExpectation,
): boolean {
  const current = readRollPendingSelection(userId)
  if (!current) return false
  if (expected?.threadId != null && current.threadId !== expected.threadId) return false
  if (
    expected?.issueId != null
    && current.issueId != null
    && current.issueId !== expected.issueId
  ) {
    return false
  }
  writeRaw(rollPendingSelectionStorageKey(userId), null)
  return true
}

/**
 * The signed-in user the non-React offer client seeds selections for.
 * The auth provider publishes it on sign-in/out so `POST /v2/roll/offer`
 * responses land in the right reader's bucket without threading React state
 * through the transport layer.
 */
let currentOfferUserId: RollPendingUserKey = null

export function setCurrentRollPendingUserId(userId: RollPendingUserKey): void {
  currentOfferUserId = userId
}

export function currentRollPendingUserId(): RollPendingUserKey {
  return currentOfferUserId
}

/** Seed the selection for whoever is currently signed in (offer-client path). */
export function seedRollPendingSelectionFromOfferForCurrentUser(
  offer: RollOfferSelectionSource,
): RollPendingSelection | null {
  return seedRollPendingSelectionFromOffer(currentOfferUserId, offer)
}

/** Clear the current signed-in user's selection (Reset / cancel paths). */
export function clearCurrentRollPendingSelection(expected?: RollPendingClearExpectation): boolean {
  return clearRollPendingSelection(currentOfferUserId, expected)
}

/** Drop every persisted selection (logout hygiene for storage-blocked fallbacks). */
export function clearAllRollPendingSelections(): void {
  memorySelection = null
  const store = storage()
  if (store) {
    try {
      const keys: string[] = []
      for (let index = 0; index < store.length; index += 1) {
        const key = store.key(index)
        if (key?.startsWith(STORAGE_PREFIX)) keys.push(key)
      }
      for (const key of keys) store.removeItem(key)
    } catch {
      // Nothing else can be cleaned up in a storage-blocked context.
    }
  }
  notifyChanged('')
}

/** Cached snapshot-per-raw-payload entry for `useSyncExternalStore` stability. */
interface RollPendingSnapshotCache {
  raw: string | null
  selection: RollPendingSelection | null
}

// Cached snapshot per raw payload so `useSyncExternalStore` keeps a stable
// reference between renders (a fresh parse every read would loop forever).
let snapshotCache: RollPendingSnapshotCache = {
  raw: null,
  selection: null,
}

function snapshotFor(userId: RollPendingUserKey): RollPendingSelection | null {
  // An unknown user reads only the anonymous bucket, which offers never seed
  // (a successful offer requires an authenticated reader, by which time the
  // auth provider has published the real user id). Known readers each read
  // only their own bucket, so an account switch cannot leak a selection.
  const raw = readRaw(rollPendingSelectionStorageKey(userId))
  if (raw === snapshotCache.raw) return snapshotCache.selection
  const selection = parseRollPendingSelection(raw)
  snapshotCache = { raw, selection }
  return selection
}

/**
 * Subscribe to same-tab writes and cross-tab `storage` events for one key.
 * Returns an unsubscribe function.
 */
export function subscribeRollPendingSelection(
  userId: RollPendingUserKey,
  onChange: () => void,
): () => void {
  const key = rollPendingSelectionStorageKey(userId)
  const listener = (changedKey: string) => {
    if (changedKey === key || changedKey === '') onChange()
  }
  listeners.add(listener)
  const onStorage = (event: StorageEvent) => {
    if (event.key === key || event.key === null) onChange()
  }
  const onCustom = (event: Event) => {
    // SAFETY: only this module dispatches CHANGED_EVENT, and it always sets
    // `detail` to a storage-key string or '' (see `notifyChanged`), so the
    // listener never reads a foreign event payload.
    const detail = (event as CustomEvent<string>).detail
    if (detail === key || detail === '') onChange()
  }
  try {
    globalThis.addEventListener('storage', onStorage)
    globalThis.addEventListener(CHANGED_EVENT, onCustom)
  } catch {
    // Storage events are best-effort; same-tab listeners above still fire.
  }
  return () => {
    listeners.delete(listener)
    try {
      globalThis.removeEventListener('storage', onStorage)
      globalThis.removeEventListener(CHANGED_EVENT, onCustom)
    } catch {
      // Already detached.
    }
  }
}

/**
 * The signed-in user's id when an auth provider is mounted, else null.
 * Reading the context directly (instead of the throwing `useAuth`) keeps
 * storage-only test harnesses and signed-out shells able to render Roll.
 */
export function useOptionalAuthUserId(): number | null {
  const auth = useContext(AuthContext)
  const id = auth?.user?.id
  return isNumber(id) ? id : null
}

/**
 * Reactive browser-owned pending selection for the signed-in user.
 * Restores across reload (localStorage) and syncs across tabs (storage event).
 */
export function useRollPendingSelection(
  userId?: RollPendingUserKey,
): RollPendingSelection | null {
  const authUserId = useOptionalAuthUserId()
  const resolvedUserId = userId !== undefined ? userId : authUserId
  return useSyncExternalStore(
    (onChange) => subscribeRollPendingSelection(resolvedUserId, onChange),
    () => snapshotFor(resolvedUserId),
    () => null,
  )
}

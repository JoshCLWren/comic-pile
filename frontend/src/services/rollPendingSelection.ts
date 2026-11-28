/**
 * Browser-owned Roll pending selection.
 *
 * A pending roll is an exact selection of one owned issue, not a server session.
 * It lives in browser storage, partitioned by the signed-in user so one reader
 * can never see another reader's selection. Reload restores it, a `storage`
 * event and a BroadcastChannel mirror it into other tabs, and only a committed
 * read/rate of that exact issue (or an explicit Reset) clears it. A failed
 * request, a cancel, or a direct read of an unrelated issue leaves it intact.
 *
 * Only classification facts are stored: an issue id, a thread id, an optional
 * display number/result and a timestamp. No server session identity, greeting
 * state, payload, or user data is retained beyond the partitioning key.
 */

export interface RollPendingSelection {
  /** Exact owned issue the reader is about to read. */
  issue_id: number
  /** Owning thread of `issue_id`. */
  thread_id: number
  /** Optional display number kept for the restored rating view. */
  issue_number?: string | null
  /** Die result attached to the offer, when one was rolled. */
  result?: number | null
  /** Client clock time of the most recent write. */
  selected_at: number
}

import {
  isNumber,
  isObject,
  isString,
  isWindowDefined,
} from '../utils/runtimeChecks'

const STORAGE_KEY_PREFIX = 'comic-pile:roll:pending:v1:'
const BROADCAST_CHANNEL_NAME = 'comic-pile:roll:pending'
const ANONYMOUS_KEY = 'anonymous'

type Listener = () => void

interface Snapshot {
  /** Effective serialized value; identical raw values share one snapshot. */
  raw: string | null
  selection: RollPendingSelection | null
}

/** Cached snapshots keep `getSnapshot` referentially stable per user key. */
const snapshots = new Map<string, Snapshot>()
const listeners = new Map<string, Set<Listener>>()
/** Channel-only values keep a selection when browser storage is blocked. */
const remoteValues = new Map<string, string>()
/** Reject an older cross-tab message that arrives after a newer local write. */
const lastMessageAt = new Map<string, number>()

type ChannelMessage = { key?: unknown; selection?: unknown; at?: unknown }

function channel(): BroadcastChannel | null {
  try {
    return globalThis.BroadcastChannel != null
      ? new BroadcastChannel(BROADCAST_CHANNEL_NAME)
      : null
  } catch {
    return null
  }
}

let broadcast: BroadcastChannel | null = null
let storageHandler: ((event: StorageEvent) => void) | null = null
let channelHandler: ((event: MessageEvent<ChannelMessage>) => void) | null = null
let transportChannel: BroadcastChannel | null = null
let transportInitialized = false

/**
 * Apply one change to the cache, then notify every subscribed reader once.
 *
 * An unchanged raw value is a no-op: it prevents the `storage` event and the
 * BroadcastChannel from double-notifying mounted components for one change.
 */
function applySnapshot(
  key: string,
  raw: string | null,
  selection: RollPendingSelection | null,
  at: number,
  broadcastLocally: boolean,
): void {
  const previous = snapshots.get(key)
  if (previous?.raw === raw) return
  snapshots.set(key, { raw, selection })
  for (const listener of listeners.get(key) ?? []) listener()
  if (broadcastLocally) {
    broadcast ??= channel()
    try {
      broadcast?.postMessage({ key, selection, at })
    } catch {
      // Storage events still mirror the change when a channel is unavailable.
    }
  }
}

/** Decode one untrusted numeric field into a positive safe integer, or null. */
function positiveInteger(value: unknown): number | null {
  if (!isNumber(value) || !Number.isSafeInteger(value) || value <= 0) return null
  return value
}

/** Parse untrusted stored JSON into a validated selection, or null. */
export function parsePendingSelection(raw: string | null | undefined): RollPendingSelection | null {
  if (!raw) return null
  try {
    const parsed: unknown = JSON.parse(raw)
    if (!isObject(parsed)) return null
    const issueId = positiveInteger(parsed.issue_id)
    const threadId = positiveInteger(parsed.thread_id)
    if (issueId === null || threadId === null) return null
    const selectedAt = positiveInteger(parsed.selected_at)
    const selection: RollPendingSelection = {
      issue_id: issueId,
      thread_id: threadId,
      selected_at: selectedAt ?? Date.now(),
    }
    if (isString(parsed.issue_number)) selection.issue_number = parsed.issue_number
    if (isNumber(parsed.result)) selection.result = parsed.result
    return selection
  } catch {
    return null
  }
}

/** Build the storage key for one signed-in reader. */
export function pendingSelectionStorageKey(userId: number | string | null | undefined): string {
  const id = userId == null || userId === '' ? ANONYMOUS_KEY : String(userId)
  return `${STORAGE_KEY_PREFIX}${encodeURIComponent(id)}`
}

/**
 * Read the effective raw record for one key.
 *
 * `undefined` means storage could not be read (private browsing); callers then
 * keep the last in-tab snapshot. A channel-only value is used only when the
 * browser has no stored record for this key.
 */
function readRaw(key: string): string | null | undefined {
  let raw: string | null
  try {
    raw = globalThis.localStorage?.getItem(key) ?? null
  } catch {
    return undefined
  }
  return raw ?? remoteValues.get(key) ?? null
}

/**
 * Read the current browser-owned selection for one reader.
 *
 * Storage is read on every call: a tab with no mounted subscriber (for example
 * one sitting on the Queue page) still sees another tab's clear when it returns
 * to Roll. The parsed value is cached by its raw record so React's
 * `useSyncExternalStore` remains referentially stable while nothing changes.
 */
export function readPendingSelection(userId: number | string | null | undefined): RollPendingSelection | null {
  const key = pendingSelectionStorageKey(userId)
  const stored = readRaw(key)
  const cached = snapshots.get(key)
  const raw = stored === undefined ? cached?.raw ?? null : stored
  if (cached?.raw === raw) return cached.selection
  const selection = parsePendingSelection(raw)
  snapshots.set(key, { raw, selection })
  return selection
}

/**
 * Persist an exact selection. Concurrent tabs converge because every write is
 * validated from the complete stored record before it replaces the snapshot.
 */
export function writePendingSelection(
  userId: number | string | null | undefined,
  selection: RollPendingSelection,
): void {
  const key = pendingSelectionStorageKey(userId)
  const stored: RollPendingSelection = {
    issue_id: selection.issue_id,
    thread_id: selection.thread_id,
    selected_at: selection.selected_at > 0 ? selection.selected_at : Date.now(),
  }
  if (selection.issue_number != null) stored.issue_number = selection.issue_number
  if (selection.result != null) stored.result = selection.result
  const raw = JSON.stringify(stored)
  remoteValues.delete(key)
  try {
    globalThis.localStorage?.setItem(key, raw)
  } catch {
    // The in-memory snapshot still serves this tab when storage is blocked.
  }
  const at = Date.now()
  lastMessageAt.set(key, at)
  applySnapshot(key, raw, stored, at, true)
}

/**
 * Clear the selection, optionally only when it still names `issueId`.
 *
 * Passing an issue id makes success paths safe against races: a newer offer
 * cannot be cleared by the response of an older rate.
 */
export function clearPendingSelection(
  userId: number | string | null | undefined,
  issueId?: number,
): void {
  const key = pendingSelectionStorageKey(userId)
  const current = readPendingSelection(userId)
  if (issueId !== undefined && (current == null || current.issue_id !== issueId)) return
  remoteValues.delete(key)
  try {
    globalThis.localStorage?.removeItem(key)
  } catch {
    // The in-memory snapshot is still cleared below.
  }
  const at = Date.now()
  lastMessageAt.set(key, at)
  applySnapshot(key, null, null, at, true)
}

/** Clear every browser-owned selection for this reader (logout / Reset). */
export function clearAllPendingSelections(userId: number | string | null | undefined): void {
  clearPendingSelection(userId)
}

/**
 * Install the cross-tab transports once per module, not once per subscriber.
 *
 * A tab that is not showing Roll has no subscriber, but its cache must still
 * follow other tabs; a tab with N mounted subscribers must not apply the same
 * remote change N times.
 */
function ensureTransport(): void {
  if (transportInitialized) return
  transportInitialized = true

  const onStorage = (event: StorageEvent): void => {
    const key = event.key
    if (!key || !key.startsWith(STORAGE_KEY_PREFIX)) return
    remoteValues.delete(key)
    const raw = event.newValue
    const at = Date.now()
    lastMessageAt.set(key, at)
    applySnapshot(key, raw ?? null, parsePendingSelection(raw), at, false)
  }
  try {
    if (isWindowDefined() && typeof window.addEventListener === 'function') {
      window.addEventListener('storage', onStorage)
      storageHandler = onStorage
    }
  } catch {
    storageHandler = null
  }

  const onMessage = (event: MessageEvent<ChannelMessage>): void => {
    const data = event.data
    if (!isObject(data) || !isString(data.key)) return
    const key = data.key
    if (!key.startsWith(STORAGE_KEY_PREFIX)) return
    const at = isNumber(data.at) ? data.at : Date.now()
    if (at < (lastMessageAt.get(key) ?? 0)) return
    lastMessageAt.set(key, at)
    const selection = isObject(data.selection)
      ? parsePendingSelection(JSON.stringify(data.selection))
      : null
    if (selection) {
      const raw = JSON.stringify(selection)
      remoteValues.set(key, raw)
      applySnapshot(key, raw, selection, at, false)
    } else {
      remoteValues.delete(key)
      applySnapshot(key, null, null, at, false)
    }
  }
  const opened = channel()
  if (opened != null) {
    try {
      opened.addEventListener('message', onMessage as (event: MessageEvent) => void)
      transportChannel = opened
      channelHandler = onMessage
    } catch {
      // A blocked channel still has the storage event as a cross-tab path.
    }
  }
}

/**
 * Subscribe one reader's selection. The cross-tab transports are module-owned;
 * this only registers a listener and returns an unsubscribe function suitable
 * for `useSyncExternalStore`.
 */
export function subscribePendingSelection(
  userId: number | string | null | undefined,
  listener: Listener,
): () => void {
  const key = pendingSelectionStorageKey(userId)
  let set = listeners.get(key)
  if (!set) {
    set = new Set<Listener>()
    listeners.set(key, set)
  }
  set.add(listener)
  ensureTransport()

  return () => {
    set!.delete(listener)
    if (set!.size === 0) listeners.delete(key)
  }
}

/** Test hook: forget cached snapshots and listeners without touching storage. */
export function resetRollPendingSelectionMemory(): void {
  snapshots.clear()
  listeners.clear()
  remoteValues.clear()
  lastMessageAt.clear()
  if (storageHandler && isWindowDefined() && typeof window.removeEventListener === 'function') {
    try {
      window.removeEventListener('storage', storageHandler)
    } catch {
      // Ignore a host that cannot unregister the listener.
    }
  }
  if (channelHandler && transportChannel) {
    try {
      transportChannel.removeEventListener(
        'message',
        channelHandler as (event: MessageEvent) => void,
      )
    } catch {
      // Ignore a channel already closed by the host.
    }
  }
  try {
    transportChannel?.close()
    broadcast?.close()
  } catch {
    // Ignore a channel already closed by the host.
  }
  storageHandler = null
  channelHandler = null
  transportChannel = null
  broadcast = null
  transportInitialized = false
}

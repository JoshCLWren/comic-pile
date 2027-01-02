/**
 * Device persistence for the reader query cache (#8406).
 *
 * Successful query data is written to localStorage under the signed-in reader
 * and restored before the first render, so a reload shows the last loaded data
 * while the session is checked. Restored entries keep their original fetch
 * time: the app's own staleTime rules decide when each one is fetched again.
 *
 * Never stored: mutations, anything read while a mutation is in flight, entries
 * already invalidated by a write, credentials, and the anonymous demo.
 */
import { useEffect } from 'react'
import { dehydrate, hydrate, type DehydratedState, type QueryClient } from '@tanstack/react-query'
import type { AuthState } from '../services/authState'
import { readAccessTokenSubject } from '../services/authCookies'
import { READER_CACHE_STORAGE_KEY, removeStoredReaderCache } from '../services/readerCacheStorage'
import type { AuthUser } from '../types'
import { isNonNullObject, isNumber, isObject, isString } from '../utils/runtimeChecks'
import { COMICVINE_DETAIL_MAX_AGE_MS, isLongLivedComicVineDetail } from './comicVineDetailCache'

const SCHEMA_VERSION = 1
export const READER_CACHE_MAX_AGE_MS = 24 * 60 * 60 * 1000
export const READER_CACHE_MAX_ENTRIES = 50
export const READER_CACHE_MAX_ENTRY_CHARS = 200_000
export const READER_CACHE_MAX_CHARS = 1_000_000
export const READER_CACHE_SAVE_DELAY_MS = 1000

const SECRET_FIELD = /^(access_token|refresh_token|csrf_token|preview_token|token|password|secret|api_key)$/i
const UNSTORED_QUERY_ROOTS: ReadonlySet<unknown> = new Set(['demo'])

type StoredQuery = DehydratedState['queries'][number]

/** The identity needed to paint the signed-in app; the email is not stored. */
type StoredReader = Pick<AuthUser, 'id' | 'username' | 'is_admin'>

interface Snapshot {
  version: number
  reader: StoredReader
  queries: StoredQuery[]
}

let restored: StoredReader | null = null
let owner: StoredReader | null = null
let requestSave: () => void = () => {}
let cancelPendingSave: () => void = () => {}

/** True when a value survives a JSON round trip unchanged and holds no secret. */
function isStorable(value: unknown): boolean {
  if (value === null || value === undefined || isString(value) || value === true || value === false) {
    return true
  }
  if (isNumber(value)) return true
  if (Array.isArray(value)) return value.every(isStorable)
  if (!isNonNullObject(value)) return false
  const prototype = Object.getPrototypeOf(value)
  if (prototype !== Object.prototype && prototype !== null) return false
  return Object.entries(value).every(([key, entry]) => !SECRET_FIELD.test(key) && isStorable(entry))
}

function isStoredQuery(value: unknown): value is StoredQuery {
  return isObject(value)
    && isString(value.queryHash)
    && Array.isArray(value.queryKey)
    && isObject(value.state)
    && value.state.status === 'success'
    && isNumber(value.state.dataUpdatedAt)
}

function parseSnapshot(raw: string): Snapshot | null {
  if (raw.length > READER_CACHE_MAX_CHARS * 1.5) return null
  try {
    const value: unknown = JSON.parse(raw)
    if (!isObject(value) || value.version !== SCHEMA_VERSION) return null
    const { reader, queries } = value
    if (!isObject(reader) || !isNumber(reader.id) || !isString(reader.username)) return null
    const entries: unknown[] | null = Array.isArray(queries) ? queries : null
    if (!entries || !entries.every(isStoredQuery)) return null
    return {
      version: SCHEMA_VERSION,
      reader: { id: reader.id, username: reader.username, is_admin: reader.is_admin === true },
      queries: entries,
    }
  } catch {
    return null
  }
}

function isFresh(query: StoredQuery, now: number): boolean {
  const maxAge = isLongLivedComicVineDetail(query.queryKey, query.state.data)
    ? COMICVINE_DETAIL_MAX_AGE_MS
    : READER_CACHE_MAX_AGE_MS
  return now - query.state.dataUpdatedAt <= maxAge
}

/** Newest entries first, within the per-entry, count and total size caps. */
function selectQueries(client: QueryClient, now: number): StoredQuery[] {
  const { queries } = dehydrate(client, {
    shouldDehydrateMutation: () => false,
    shouldDehydrateQuery: (query) =>
      query.state.status === 'success'
      && !query.state.isInvalidated
      && !UNSTORED_QUERY_ROOTS.has(query.queryKey[0]),
  })
  queries.sort((left, right) => right.state.dataUpdatedAt - left.state.dataUpdatedAt)

  const selected: StoredQuery[] = []
  let total = 0
  for (const query of queries) {
    if (selected.length >= READER_CACHE_MAX_ENTRIES) break
    if (!isFresh(query, now) || !isStorable(query.queryKey) || !isStorable(query.state.data)) continue
    const size = JSON.stringify(query).length
    if (size > READER_CACHE_MAX_ENTRY_CHARS || total + size > READER_CACHE_MAX_CHARS) continue
    total += size
    selected.push(query)
  }
  return selected
}

/** Whether the stored credential still names this reader (another tab may sign in). */
function ownsStoredSession(reader: StoredReader, token: string | null): boolean {
  return token !== null && readAccessTokenSubject(token) === reader.username
}

function save(client: QueryClient, storedToken: () => string | null): void {
  if (!owner || !ownsStoredSession(owner, storedToken())) return
  // A write is in flight: the cache may be optimistic, and the stored copy may
  // be older than what the server is about to hold.
  if (client.isMutating() > 0) {
    removeStoredReaderCache()
    return
  }
  const snapshot: Snapshot = {
    version: SCHEMA_VERSION,
    reader: owner,
    queries: selectQueries(client, Date.now()),
  }
  try {
    localStorage.setItem(READER_CACHE_STORAGE_KEY, JSON.stringify(snapshot))
  } catch {
    // Quota or policy refused the write: keep no half-trusted older copy.
    removeStoredReaderCache()
  }
}

/**
 * Put the stored reader's data back into the cache, when the stored token names
 * that reader. Anything else on disk (corrupt, old schema, another account,
 * signed out) is dropped.
 *
 * @returns The restored reader, or null.
 */
function restore(client: QueryClient, token: string | null): StoredReader | null {
  let raw: string | null
  try {
    raw = localStorage.getItem(READER_CACHE_STORAGE_KEY)
  } catch {
    return null
  }
  if (raw === null) return null
  const snapshot = parseSnapshot(raw)
  if (!snapshot || !ownsStoredSession(snapshot.reader, token)) {
    removeStoredReaderCache()
    return null
  }
  const now = Date.now()
  hydrate(client, { mutations: [], queries: snapshot.queries.filter((query) => isFresh(query, now)) })
  return snapshot.reader
}

/**
 * Restore the stored cache and keep it up to date. Called once at app mount,
 * so test clients never touch browser storage.
 *
 * @returns Cleanup that stops saving.
 */
export function startReaderCachePersistence(
  client: QueryClient,
  storedToken: () => string | null,
): () => void {
  restored = restore(client, storedToken())

  let timer: ReturnType<typeof setTimeout> | null = null
  const cancel = () => {
    if (timer !== null) clearTimeout(timer)
    timer = null
  }
  const flush = () => {
    cancel()
    save(client, storedToken)
  }
  const schedule = () => {
    timer ??= setTimeout(flush, READER_CACHE_SAVE_DELAY_MS)
  }
  requestSave = schedule
  cancelPendingSave = cancel

  const unsubscribeQueries = client.getQueryCache().subscribe((event) => {
    if (event.type === 'updated' || event.type === 'removed') schedule()
  })
  const unsubscribeMutations = client.getMutationCache().subscribe((event) => {
    if (event.type === 'updated') schedule()
  })
  window.addEventListener('pagehide', flush)

  return () => {
    cancel()
    unsubscribeQueries()
    unsubscribeMutations()
    window.removeEventListener('pagehide', flush)
    requestSave = () => {}
    cancelPendingSave = () => {}
    restored = null
    owner = null
  }
}

/** Sign-out and account switch: forget the reader and everything stored. */
export function forgetReaderCache(): void {
  cancelPendingSave()
  restored = null
  owner = null
  removeStoredReaderCache()
}

/**
 * Auth state for the first render: signed in when a stored cache matched the
 * stored token, so its data shows at once. The session check still runs and
 * signs the reader out if the server rejects it.
 */
export function initialAuthState(onPublicAuthPage: boolean): AuthState {
  const reader = onPublicAuthPage ? null : restored
  return {
    status: reader ? 'authenticated' : 'checking',
    isLoading: !reader,
    user: reader,
    error: null,
    retryCount: 0,
    lastRetryAt: null,
  }
}

/** Drop the restored data if the server answers with a different reader id. */
export function reconcileRestoredReader(client: QueryClient, reader: AuthUser): void {
  if (!restored || restored.id === reader.id) return
  forgetReaderCache()
  void client.resetQueries()
}

/** Save only under the reader the server has confirmed or the cache restored. */
export function useReaderCacheOwner({ status, user }: AuthState): void {
  useEffect(() => {
    owner = status === 'authenticated' && user
      ? { id: user.id, username: user.username, is_admin: user.is_admin }
      : null
    if (owner) requestSave()
  }, [status, user])
}

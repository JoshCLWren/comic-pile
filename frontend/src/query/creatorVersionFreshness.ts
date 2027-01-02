/**
 * Keeps creator reads on the device until the reader library version moves
 * (#8403, #8410). Creator lists, showcases, details, summaries, comparisons,
 * discoveries and drill-downs are all derived from the reader's library, so the
 * one version from #8403 decides whether stored pages may be shown.
 *
 * The version is asked once on app open. It is asked again when the app returns
 * to the foreground or comes back online, and after a local write. Unchanged
 * means no creator request is made; a moved version invalidates the pages that
 * were loaded before the answer. A failed check or write keeps the stored
 * version and the device data.
 */
import {
  focusManager,
  onlineManager,
  type Query,
  type QueryClient,
  type QueryKey,
} from '@tanstack/react-query'
import { defaultHttpClient, type HttpClient } from '../services/httpClient'
import { typedOperation } from '../services/typedOperation'
import {
  onReaderCacheOwner,
  READER_CACHE_MAX_AGE_MS,
  readerCacheOwnerId,
  readerLibraryStamp,
  rememberLibraryStamp,
} from './readerCachePersistence'
import { queryKeys } from './queryKeys'

/** A burst of writes is answered by one version check. */
export const CREATOR_VERSION_WRITE_DELAY_MS = 300

const CREATOR_AREAS: readonly QueryKey[] = [queryKeys.creators.all, queryKeys.creator.all]

interface Check {
  loadedBy: number
  afterLocalWrite: boolean
}

let recheck: (() => void) | null = null

/** True when the version, not a timer or a tab return, decides what is stale. */
export function versionDecidesCreatorAreas(): boolean {
  return recheck !== null
}

/** True when the version, not a timer or a tab return, decides what is stale. */
export function versionDecidesCreatorAreas(): boolean {
  return recheck !== null
}

/** `staleTime` for an infinite creator read: its own, or the version's grace. */
export function creatorAreaStaleTime(otherwise: number): number {
  return recheck ? Infinity : otherwise
}

/** Refetch on mount for a creator read: always, unless the version decides. */
export function creatorAreaRefetchOnMount(): boolean | 'always' {
  return recheck ? true : 'always'
}

/** Focus refetch for a creator read: always, unless the version decides. */
export function creatorAreaFocusRefetch(): 'always' | false {
  return recheck ? false : 'always'
}

/** Keep restored creator data in memory at least as long as it may be stored. */
export function creatorAreaGcTime(): number {
  return READER_CACHE_MAX_AGE_MS
}

/** Ask for the version now, in place of refetching a creator area. */
export function recheckCreatorVersion(): boolean {
  recheck?.()
  return recheck !== null
}

/**
 * Put the library version in charge of creator reads. Call before stored data
 * is restored, so the restored queries get the area defaults.
 *
 * @returns Cleanup that stops asking.
 */
export function startCreatorVersionFreshness(
  client: QueryClient,
  http: HttpClient = defaultHttpClient(),
): () => void {
  for (const queryKey of CREATOR_AREAS) {
    client.setQueryDefaults(queryKey, {
      staleTime: Infinity,
      gcTime: creatorAreaGcTime(),
      refetchOnWindowFocus: false,
      refetchOnReconnect: false,
    })
  }

  let asking = false
  let next: Check | null = null
  let timer: ReturnType<typeof setTimeout> | null = null

  const run = async (check: Check): Promise<void> => {
    const reader = readerCacheOwnerId()
    if (reader === null) return
    if (asking) {
      next = {
        loadedBy: Math.max(next?.loadedBy ?? 0, check.loadedBy),
        afterLocalWrite: check.afterLocalWrite && (next?.afterLocalWrite ?? true),
      }
      return
    }
    asking = true
    try {
      const current = await typedOperation(http, 'get', '/api/v2/libraryVersion', {
        config: { skipAuthRedirect: true },
      })
      const known = readerLibraryStamp()
      // A snapshot written before the stamp existed does not name a version:
      // its creator pages may be from any reader state, so reload them once.
      const moved = known === null
        || known.version !== current.version
        || known.as_of !== current.as_of
      // Signing out or switching accounts while waiting makes the answer nobody's.
      if (moved && readerCacheOwnerId() === reader) {
        rememberLibraryStamp({ version: current.version, as_of: current.as_of })
        void invalidateCreatorAreas(client, check.loadedBy, check.afterLocalWrite)
      }
    } catch {
      // Offline or a server error: keep the device data and the old version.
    } finally {
      asking = false
      const queued = next
      next = null
      if (queued) void run(queued)
    }
  }

  const checkNow = () => void run({ loadedBy: Date.now(), afterLocalWrite: false })
  recheck = checkNow

  const stopOwner = onReaderCacheOwner(checkNow)
  const stopWrites = client.getMutationCache().subscribe((event) => {
    if (event.type !== 'updated') return
    if (event.action.type !== 'success' && event.action.type !== 'error') return
    const settledAt = Date.now()
    if (timer !== null) clearTimeout(timer)
    timer = setTimeout(() => {
      timer = null
      void run({ loadedBy: settledAt, afterLocalWrite: true })
    }, CREATOR_VERSION_WRITE_DELAY_MS)
  })
  const stopFocus = focusManager.subscribe((focused) => {
    if (focused) checkNow()
  })
  const stopOnline = onlineManager.subscribe((online) => {
    if (online) checkNow()
  })

  return () => {
    if (timer !== null) clearTimeout(timer)
    timer = null
    next = null
    recheck = null
    stopOwner()
    stopWrites()
    stopFocus()
    stopOnline()
  }
}

/**
 * The version moved: every creator page loaded by `loadedBy` is stale. Data
 * loaded later, such as a write's own refetch, already reflects the change.
 * After a local write, reads already on their way are kept rather than cancelled.
 */
async function invalidateCreatorAreas(
  client: QueryClient,
  loadedBy: number,
  afterLocalWrite: boolean,
): Promise<void> {
  const predicate = (query: Query) => query.state.dataUpdatedAt <= loadedBy
  await Promise.all(
    CREATOR_AREAS.map((queryKey) =>
      client.invalidateQueries({ queryKey, predicate }, { cancelRefetch: !afterLocalWrite }),
    ),
  )
}
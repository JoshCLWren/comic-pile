/**
 * Keeps the device's library, queue, reading-list and comic-wall data current
 * from the one reader library version (#8403, #8409).
 *
 * The version is asked once on app open. It is asked again when the app returns
 * to the foreground or back online, and after a local write. Unchanged means no
 * area is requested; changed means the older data is stale. A failed check or
 * write leaves the stored version where it was.
 */
import { focusManager, onlineManager, type QueryClient } from '@tanstack/react-query'
import { defaultHttpClient, type HttpClient } from '../services/httpClient'
import { onServerWriteSettled } from '../services/serverWriteSignal'
import { typedOperation } from '../services/typedOperation'
import { invalidateDeviceAreas, keepDeviceAreasUntilVersionMoves } from './libraryVersionCacheEffects'
import {
  onReaderCacheOwner,
  readerCacheOwnerId,
  readerLibraryStamp,
  rememberLibraryStamp,
} from './readerCachePersistence'

/** A burst of writes is answered by one version check. */
export const LIBRARY_VERSION_WRITE_DELAY_MS = 300

interface Check {
  loadedBy: number
  afterLocalWrite: boolean
}

let recheck: (() => void) | null = null

/** True when the version, not a timer or a tab return, decides what is stale. */
export function versionDecidesAreas(): boolean {
  return recheck !== null
}

/** `staleTime` for an area read: its own, unless the version decides. */
export function areaStaleTime(otherwise: number): number {
  return recheck ? Infinity : otherwise
}

/** Focus refetch for an area read: always, unless the version decides. */
export function areaFocusRefetch(): 'always' | false {
  return recheck ? false : 'always'
}

/**
 * Ask for the version now, in place of refetching an area.
 *
 * @returns False when the version is not in charge and the caller must refetch.
 */
export function recheckLibraryVersion(): boolean {
  recheck?.()
  return recheck !== null
}

/**
 * Put the library version in charge of the areas. Call before stored data is
 * restored, so the restored queries get the area defaults.
 *
 * @returns Cleanup that stops asking.
 */
export function startLibraryFreshness(
  client: QueryClient,
  http: HttpClient = defaultHttpClient(),
): () => void {
  keepDeviceAreasUntilVersionMoves(client)

  let asking = false
  let next: Check | null = null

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
      const moved = known?.version !== current.version || known.as_of !== current.as_of
      // Signing out or switching accounts while waiting makes the answer nobody's.
      if (moved && readerCacheOwnerId() === reader) {
        rememberLibraryStamp({ version: current.version, as_of: current.as_of })
        void invalidateDeviceAreas(client, check.loadedBy, check.afterLocalWrite)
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

  let timer: ReturnType<typeof setTimeout> | null = null
  const stopOwner = onReaderCacheOwner(checkNow)
  const stopWrites = onServerWriteSettled(() => {
    const settledAt = Date.now()
    if (timer !== null) clearTimeout(timer)
    timer = setTimeout(() => {
      timer = null
      void run({ loadedBy: settledAt, afterLocalWrite: true })
    }, LIBRARY_VERSION_WRITE_DELAY_MS)
  })
  const stopFocus = focusManager.subscribe((focused) => {
    if (focused) checkNow()
  })
  const stopOnline = onlineManager.subscribe((online) => {
    if (online) checkNow()
  })

  return () => {
    if (timer !== null) clearTimeout(timer)
    next = null
    recheck = null
    stopOwner()
    stopWrites()
    stopFocus()
    stopOnline()
  }
}

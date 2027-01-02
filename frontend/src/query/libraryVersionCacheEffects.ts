/**
 * Cache effects of the reader library version (#8409): which reads live on the
 * device until that version moves or a local write invalidates them.
 */
import type { Query, QueryClient, QueryKey } from '@tanstack/react-query'
import { librarySearchKeys } from './librarySearchKeys'
import { queryKeys } from './queryKeys'
import { READER_CACHE_MAX_AGE_MS } from './readerCachePersistence'

/** Library, queue and reading-list reads. */
const LIST_AREAS: readonly QueryKey[] = [
  queryKeys.queue.all,
  queryKeys.dependencies.blockingBatchAll(),
  queryKeys.completed.all,
  librarySearchKeys.all,
  queryKeys.customCBLs.list(),
  [...queryKeys.customCBLs.all, 'detail'],
  queryKeys.customCBLs.readers(),
  [...queryKeys.customCBLs.all, 'abandonments'],
]

/** The comic wall (`/api/v2/ambientCovers`). */
const COMIC_WALL: QueryKey = [...queryKeys.covers.all, 'ambient']

/** Device data stays fresh, and stays in memory as long as it may stay stored. */
export function keepDeviceAreasUntilVersionMoves(client: QueryClient): void {
  for (const queryKey of [...LIST_AREAS, COMIC_WALL]) {
    client.setQueryDefaults(queryKey, {
      staleTime: Infinity,
      gcTime: READER_CACHE_MAX_AGE_MS,
      refetchOnWindowFocus: false,
    })
  }
}

/**
 * The version moved: everything loaded by `loadedBy` is stale. Data loaded
 * later, such as a write's own refetch, already reflects the change.
 *
 * After a local write, reads already on their way are kept, and the decorative
 * comic wall is only marked stale, so one rating does not page it again.
 */
export async function invalidateDeviceAreas(
  client: QueryClient,
  loadedBy: number,
  afterLocalWrite: boolean,
): Promise<void> {
  const predicate = (query: Query) => query.state.dataUpdatedAt <= loadedBy
  await Promise.all([
    ...LIST_AREAS.map((queryKey) =>
      client.invalidateQueries({ queryKey, predicate }, { cancelRefetch: !afterLocalWrite })),
    client.invalidateQueries({
      queryKey: COMIC_WALL,
      predicate,
      refetchType: afterLocalWrite ? 'none' : 'active',
    }),
  ])
}

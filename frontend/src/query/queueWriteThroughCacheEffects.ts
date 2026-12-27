import type { QueryClient, QueryKey } from '@tanstack/react-query'
import type { components } from '../generated/openapi'
import { queryKeys } from './queryKeys'
import { seedRollWriteThrough } from './rollWriteThroughCacheEffects'

/*
 * Write-through cache effects for Queue moves and shuffles (#7514). A move or
 * shuffle returns the Roll pool and the first Queue page it committed. The
 * browser writes them into the cache and starts no follow-up read. A move
 * changes order only, so the active count, the excluded shelf and the issue
 * cards stay as they are. Any missing or out-of-date part falls back to the
 * old invalidation.
 */

/** The resources a Queue move or shuffle returns. */
export type QueueWriteThrough = components['schemas']['QueueWriteThrough']

/**
 * Seed the Roll reads and the default Queue list from a write's reply.
 *
 * @param listKey - Query key of the default Queue list (position order, no search).
 * @returns true when every part was seeded.
 */
export async function seedQueueWriteThrough(
  client: QueryClient,
  reply: QueueWriteThrough | void,
  listKey: QueryKey,
): Promise<boolean> {
  const page = reply?.queue_page
  if (!reply || !page) return false
  if (!(await seedRollWriteThrough(client, reply))) return false
  const isList = (key: QueryKey) => JSON.stringify(key) === JSON.stringify(listKey)
  await client.cancelQueries({ queryKey: listKey, exact: true })
  client.setQueryData(listKey, { pages: [page], pageParams: [null] })
  // A Queue list with another search, sort or filter is out of order now.
  // Reset it the same way the old invalidation did (#933).
  await client.resetQueries({ queryKey: queryKeys.queue.pages(), predicate: query => !isList(query.queryKey) })
  return true
}

/**
 * Seed the cache from a Queue write's reply, or run the old invalidation when
 * the reply cannot be used.
 */
export async function reconcileQueueWrite(
  client: QueryClient,
  reply: QueueWriteThrough | void,
  listKey: QueryKey,
  invalidate: (client: QueryClient) => Promise<void>,
): Promise<void> {
  if (await seedQueueWriteThrough(client, reply, listKey)) return
  await invalidate(client)
}

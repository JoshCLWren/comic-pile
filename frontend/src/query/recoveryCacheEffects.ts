import type { QueryClient } from '@tanstack/react-query'
import { invalidateAfterUndo } from './cacheEffects'
import { queryKeys } from './queryKeys'

/**
 * Refresh every surface a duplicate reconciliation apply or undo rewrites.
 *
 * Merging two owned issues moves read events, ratings, list entries and
 * provider mappings, so this is a read-state reversal, not only a detection
 * refresh: the shared undo pass reconciles Queue, Roll, History, Reading List
 * and plan readers, while the detection list and reading graph re-read the
 * canonical/alias state that just changed (#6159).
 *
 * Kept beside, not inside, the baselined `cacheEffects` module so the
 * recovery composition can grow without exceeding its file-size cap.
 */
export async function invalidateAfterDuplicateReconciliation(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({
      queryKey: queryKeys.issueDuplicateReconciliation.all,
    }),
    invalidateAfterUndo(client),
    client.invalidateQueries({ queryKey: queryKeys.readingGraph.all }),
  ])
}

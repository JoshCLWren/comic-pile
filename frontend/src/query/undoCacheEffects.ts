import { refreshIssueAffinity } from './affinityCacheEffects'
import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'
import { invalidateAfterQueueMovement } from './queueCacheEffects'

/**
 * Undo cache effects (#7422). Moved out of the central cacheEffects.ts so
 * undo and session-restore changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/**
 * Refresh every surface an undo rewrites (#3194).
 *
 * An undo restores queue order/membership, the roll-scoped Roll, and the
 * history aggregates that count reads and ratings, so this composes the
 * queue-movement refresh and adds the undo-specific surfaces: the next undo
 * evidence (`undo.all`) and the Activity/Reader Stats history.
 *
 * TanStack Query refetches invalidated active queries — callers must not also
 * call `refetch()` for a key this helper already refreshes.
 */
export async function invalidateAfterUndo(client: QueryClient): Promise<void> {
  // The Last read strip renders the committed rate response from a cache-only
  // entry (#2720). Undo reverts that rating, so the entry is dropped rather
  // than left to show "Saved rating" for a rating that no longer exists (#6026).
  client.setQueryData(queryKeys.roll.lastRead(), null)
  // Undo can revert a rating correction, so affinity history must refit
  // without holding up the undo pass.
  void refreshIssueAffinity(client)
  await Promise.all([
    invalidateAfterQueueMovement(client),
    client.invalidateQueries({ queryKey: queryKeys.undo.all }),
    // Undo restores read state, ratings, blockers, and history across views.
    client.invalidateQueries({ queryKey: queryKeys.activity.all }),
    client.invalidateQueries({ queryKey: queryKeys.readerStats.all }),
    client.invalidateQueries({ queryKey: queryKeys.thread.all }),
    client.invalidateQueries({ queryKey: queryKeys.issueCards.all }),
    client.invalidateQueries({ queryKey: queryKeys.dependencies.all }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
  ])
}

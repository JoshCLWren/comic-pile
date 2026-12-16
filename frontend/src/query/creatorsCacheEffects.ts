import { refreshIssueAffinity } from './affinityCacheEffects'
import type { QueryClient } from '@tanstack/react-query'
import type { Thread } from '../types'
import { queryKeys } from './queryKeys'

/**
 * Creators cache effects (#6897). Moved out of the central
 * cacheEffects.ts so creators changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/**
 * Refresh creator analytics after a series' manual creator credits change so
 * add/edit/remove shows up on the Creators pages without a full page reload
 * (#3461). The creator browse list, detail, summaries, comparison, team
 * chemistry, and metric drilldowns are all server-derived from those credits,
 * so every `creators`/`creator` query prefix is invalidated.
 */
export async function invalidateAfterCreatorCreditChange(client: QueryClient): Promise<void> {
  void refreshIssueAffinity(client)
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.creators.all }),
    client.invalidateQueries({ queryKey: queryKeys.creator.all }),
  ])
}

/**
 * Update a single thread's metadata in every loaded Queue infinite-query page
 * in-place. Use this for mutations that change thread metadata (title, notes,
 * issues_remaining, rating) without changing queue ordering or membership.
 *
 * Returns immediately — no network refetch is triggered for the Queue list.
 */
export function applyEditedThreadToQueuePages(
  client: QueryClient,
  updatedThread: Thread,
): void {
  const patchLoadedPages = (old: { pages: Array<{ threads: Thread[] }> } | undefined) => {
    if (!old) return old
    return {
      ...old,
      pages: old.pages.map((page) => ({
        ...page,
        threads: page.threads.map((t) =>
          t.id === updatedThread.id ? { ...t, ...updatedThread } : t,
        ),
      })),
    }
  }

  client.setQueriesData(
    { queryKey: queryKeys.queue.pages() },
    patchLoadedPages,
  )
  // Finished Series has a separate cursor/cache from the active Queue.
  // Renames must update already-loaded completed rows too.
  client.setQueriesData(
    { queryKey: queryKeys.completed.pages() },
    patchLoadedPages,
  )

  client.setQueryData(queryKeys.thread.detail(updatedThread.id), updatedThread)
  client.setQueryData(queryKeys.thread.summary(updatedThread.id), updatedThread)
}
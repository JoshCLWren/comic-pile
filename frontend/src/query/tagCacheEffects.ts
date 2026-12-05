import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Refresh every surface a tag mutation rewrites (issue #3032).
 *
 * Tag creates/updates/deletes and (bulk) assignment changes rewrite the tag
 * list, usage counts, and the effective tags of every touched target. The
 * Roll screen renders the rolled issue's effective tags inline, so the roll
 * bootstrap joins the refresh; the bootstrap refetch is what re-renders Roll
 * without navigating away. Other entity caches (queue pages, thread detail)
 * do not embed tags and stay untouched.
 *
 * TanStack Query refetches invalidated active queries — callers must not also
 * call `refetch()` for a key this helper already refreshes.
 */
export async function invalidateAfterTagMutation(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.tags.all }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.bootstrap(),
      exact: true,
    }),
    client.invalidateQueries({ queryKey: queryKeys.roll.tagFilters() }),
    // A tag assignment can change the effective result of an active persistent
    // Roll constraint, so the canonical pool reads must refresh too.
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
  ])
}

/**
 * Refresh every Roll read after the reader changes the persistent tag
 * constraint (#5962). The constraint narrows the canonical eligible pool, so
 * bootstrap, the scoped eligible ids and the visible card batch can all change
 * without any die, snooze or Queue write.
 */
export async function invalidateAfterRollTagFilterUpdate(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.roll.tagFilters() }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.bootstrap(),
      exact: true,
    }),
    client.invalidateQueries({
      queryKey: queryKeys.roll.eligibleIssueIdsAll(),
    }),
    client.invalidateQueries({ queryKey: queryKeys.roll.issueCardsAll() }),
  ])
}

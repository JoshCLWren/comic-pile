import { refreshIssueAffinity } from './affinityCacheEffects'
import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Tags domain cache effects (#6897). Moved out of the central
 * cacheEffects.ts so tags changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/**
 * Refresh every surface a tag mutation rewrites (issue #3032).
 *
 * Tag creates/updates/deletes and (bulk) assignment changes rewrite the tag
 * list, usage counts, and the effective tags of every touched target. Other
 * entity caches (queue pages, thread detail) do not embed tags and stay
 * untouched.
 *
 * TanStack Query refetches invalidated active queries — callers must not also
 * call `refetch()` for a key this helper already refreshes.
 */
export async function invalidateAfterTagMutation(
  client: QueryClient,
): Promise<void> {
  void refreshIssueAffinity(client)
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.tags.all }),
  ])
}
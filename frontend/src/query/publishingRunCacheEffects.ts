import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * A changed finished-publishing mark (#6795) decides whether the series can
 * land on Roll's Finish Him! face, so refetch the eligible pool that carries
 * the face plan. Queue rows and thread detail are patched by the caller.
 */
export async function invalidateAfterPublishingRunChange(
  client: QueryClient,
): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
}

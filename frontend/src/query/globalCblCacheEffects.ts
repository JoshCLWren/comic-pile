import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Cache effects for shared CBL definition mutations.
 *
 * Sibling of `cacheEffects.ts` (kept separate so that module stays under the
 * file-size ratchet); the same centralized-cache-effect rules apply here.
 *
 * Refresh shared-definition discovery/detail and the affected participation
 * views after an adoption, removal, or trusted authored edit.
 *
 * Reader/detail invalidation refreshes authored fields while keeping each
 * reader's personal UI state (and server-stored skips/overlap choices) intact.
 */
export async function invalidateAfterGlobalCblDefinitionMutation(
  client: QueryClient,
  options: { definitionId?: number; participationListId?: number | null } = {},
): Promise<void> {
  const tasks: Promise<unknown>[] = [
    client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true }),
  ]
  if (options.definitionId != null) {
    tasks.push(
      client.invalidateQueries({
        queryKey: queryKeys.globalCblDefinitions.detail(options.definitionId),
      }),
    )
  }
  if (options.participationListId != null) {
    tasks.push(
      client.invalidateQueries({ queryKey: queryKeys.customCBLs.detail(options.participationListId) }),
    )
    tasks.push(
      client.invalidateQueries({ queryKey: queryKeys.customCBLs.reader(options.participationListId) }),
    )
    // A shared authored edit propagates to every adopter's participation.
    tasks.push(client.invalidateQueries({ queryKey: queryKeys.customCBLs.readers() }))
  } else {
    tasks.push(client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }))
  }
  await Promise.all(tasks)
}

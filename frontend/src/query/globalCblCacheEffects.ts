import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Cache effects for shared CBL definition mutations (adopt, remove, authored edit).
 *
 * Lives outside `cacheEffects.ts` to keep that module under its file-size
 * ratchet cap; like `cacheEffects.ts`, this is the only place these
 * invalidations should be issued from.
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

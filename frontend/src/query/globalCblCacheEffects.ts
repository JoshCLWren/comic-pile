import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Shared global CBL definition discovery/adoption changed (#6291).
 *
 * Discovery lists carry each reader's own adoption state, so every reader in
 * this client re-reads them after an adoption change.
 */
export async function invalidateGlobalCblDefinitions(client: QueryClient): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all() })
}

/**
 * A shared definition was adopted or removed; refresh definition discovery and
 * the affected personal lists.
 *
 * Adoption never clones the definition: it links the reader's own list to it,
 * so that list's detail and reader projections are refreshed alongside the
 * discovery keys. The `.cbl` export is a reader-triggered download, not a
 * cached query, so it needs no invalidation here.
 */
export async function invalidateAfterGlobalCblAdoptionChange(
  client: QueryClient,
  customCblListId?: number | null,
): Promise<void> {
  await Promise.all([
    invalidateGlobalCblDefinitions(client),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.list() }),
    ...(customCblListId
      ? [
          client.invalidateQueries({ queryKey: queryKeys.customCBLs.detail(customCblListId) }),
          client.invalidateQueries({ queryKey: queryKeys.customCBLs.reader(customCblListId) }),
        ]
      : []),
  ])
}

/**
 * A shared definition adoption was removed for one reader.
 *
 * The definition itself survives, so discovery re-reads and every personal
 * list projection is revalidated: the removed list may no longer resolve, and
 * another reader's view must not change.
 */
export async function invalidateAfterGlobalCblAdoptionRemoval(client: QueryClient): Promise<void> {
  await Promise.all([
    invalidateGlobalCblDefinitions(client),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
  ])
}

/**
 * A trusted shared-definition edit propagated to adopters (#6291).
 *
 * Invalidation refetches server state only, so every affected reader's
 * authored view (list, detail, reader and export projections) converges on the
 * edited definition while each reader's personal UI state — open dialogs,
 * local skips and overlap choices, scroll position — is left untouched. The
 * `customCBLs` prefix covers every adopter's lists without knowing their ids.
 */
export async function invalidateAfterGlobalCblDefinitionEdit(
  client: QueryClient,
  definitionId: number,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all() }),
    client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.detail(definitionId) }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
  ])
}
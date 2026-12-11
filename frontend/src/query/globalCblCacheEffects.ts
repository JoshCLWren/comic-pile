import type { QueryClient } from '@tanstack/react-query'
import type {
  GlobalCblAdoption,
  GlobalCblDefinitionEdit,
  GlobalCblDefinitionList,
} from '../services/api-global-cbl-definitions'
import { queryKeys } from './queryKeys'
import { invalidateAfterQueueMovement, invalidateReadingEligibility } from './cacheEffects'

/**
 * Refresh every shared-definition surface without touching any Reading List
 * cache (#6291), e.g. after a removal whose participation list is unknown.
 */
export async function invalidateGlobalCblDefinitions(client: QueryClient): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all })
}

/**
 * Apply an adoption of a shared CBL definition to the cache (#6288/#6291).
 *
 * Adoption uses the shared definition without cloning it: the caller receives
 * exactly one participation Reading List. Refresh every surface that reads
 * adoption state (definition lists/details) plus the new participation list
 * and the surfaces derived from it.
 */
export async function applyAdoptedGlobalCblDefinition(
  client: QueryClient,
  adoption: GlobalCblAdoption,
): Promise<void> {
  const listId = adoption.custom_cbl_list_id
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.detail(listId) }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.reader(listId) }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    invalidateAfterQueueMovement(client),
  ])
}

/**
 * Apply the removal of one's own adoption of a shared definition (#6288/#6291).
 *
 * The removal is scoped to the current reader: the shared definition, its
 * entries, and every other reader's participation are untouched. Only the
 * caller's participation list disappears, so its caches are removed while the
 * definition caches are merely invalidated (they still exist server-side).
 */
export async function applyRemovedGlobalCblAdoption(
  client: QueryClient,
  definitionId: number,
  listId: number,
): Promise<void> {
  client.removeQueries({ queryKey: queryKeys.customCBLs.detail(listId), exact: true })
  client.removeQueries({ queryKey: queryKeys.customCBLs.reader(listId), exact: true })
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all }),
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    invalidateReadingEligibility(client, { includeAuthoringLists: true }),
  ])
}

/**
 * Apply a trusted shared-definition edit to the cache (#6288/#6291).
 *
 * The edit propagates into every adopter's participation, so the definition
 * detail is seeded and every definition list page is patched in place, then
 * the whole definition prefix and every Reading List surface are invalidated
 * (not removed): each reader's authored view refetches while personal UI
 * state (skips, overlap choices, reading history, in-progress drafts keyed by
 * list identity) is preserved.
 */
export async function applyGlobalCblDefinitionEdit(
  client: QueryClient,
  result: GlobalCblDefinitionEdit,
): Promise<void> {
  const definition = result.definition
  client.setQueryData(queryKeys.globalCblDefinitions.detail(definition.id), definition)
  for (const [key, page] of client.getQueriesData<GlobalCblDefinitionList>({
    queryKey: queryKeys.globalCblDefinitions.lists(),
  })) {
    if (!page || !Array.isArray(page.definitions)) continue
    const index = page.definitions.findIndex((summary) => summary.id === definition.id)
    if (index === -1) continue
    const next: GlobalCblDefinitionList = {
      ...page,
      definitions: page.definitions.map((summary) =>
        summary.id === definition.id
          ? {
              ...summary,
              definition_key: definition.definition_key,
              name: definition.name,
              description: definition.description ?? null,
              mode: definition.mode,
              authority_user_id: definition.authority_user_id,
              is_authority: definition.is_authority,
              authority_custom_cbl_list_id: definition.authority_custom_cbl_list_id ?? null,
              source_cbl_source_list_id: definition.source_cbl_source_list_id ?? null,
              source_revision_sha: definition.source_revision_sha ?? null,
              source_content_hash: definition.source_content_hash ?? null,
              revision: definition.revision,
              created_at: definition.created_at,
              updated_at: definition.updated_at,
              entry_count: definition.entry_count,
              adopter_count: definition.adopter_count,
            }
          : summary,
      ),
    }
    client.setQueryData(key, next)
  }
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.globalCblDefinitions.all }),
    // Authored view for every adopter of this definition: refetch in place so
    // personal skips, overlap choices and reading history are never discarded.
    client.invalidateQueries({ queryKey: queryKeys.customCBLs.all }),
    client.invalidateQueries({ queryKey: queryKeys.readingPlans.all }),
    invalidateReadingEligibility(client, { includeAuthoringLists: true }),
  ])
}

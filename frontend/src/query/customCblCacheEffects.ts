import type { QueryClient } from '@tanstack/react-query'
import type { CustomCBL, CustomCBLListItem, ReplacementUndoSnapshot } from '../services/api-custom-cbl'
import { queryKeys } from './queryKeys'
import { invalidateReadingEligibility } from './cacheEffects'

/**
 * Custom CBL cache effects (#6897). Moved out of the central
 * cacheEffects.ts so customCBL changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/**
 * Apply a created custom CBL to the cache and refresh the list view.
 * Mirrors the pattern used in CustomCBLBuilder.tsx create mutation.
 */
export async function applyCreatedCustomCBL(
  client: QueryClient,
  created: CustomCBL,
): Promise<void> {
  client.setQueryData(queryKeys.customCBLs.detail(created.id), created)
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true })
  await invalidateReadingEligibility(client)
}

/**
 * Apply an updated custom CBL to the cache and refresh the list view.
 * Mirrors the pattern used in CustomCBLBuilder.tsx save mutation.
 */
export async function applyUpdatedCustomCBL(
  client: QueryClient,
  saved: CustomCBL,
): Promise<void> {
  client.setQueryData(queryKeys.customCBLs.detail(saved.id), saved)
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.definitions })
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true })
  await client.invalidateQueries({
    queryKey: queryKeys.cblSources.readingListCandidates(saved.id),
    exact: true,
  })
  await invalidateReadingEligibility(client)
}

/** Cache (or clear with an explicit null) one exact list's replacement Undo token. */
export function setReplacementUndoSnapshot(client: QueryClient, listId: number, snapshot: ReplacementUndoSnapshot | null): void {
  const key = queryKeys.customCBLs.replacementUndo(listId)
  client.setQueryData(key, snapshot)
  if (snapshot === null) {
    // Revalidate so mounted hooks converge on the server's cleared state.
    void client.invalidateQueries({ queryKey: key, exact: true })
  }
}

/**
 * Remove a custom CBL from the cache and refresh the list view.
 * Mirrors the pattern used in CustomCBLBuilder.tsx delete mutation.
 */
export async function applyDeletedCustomCBL(
  client: QueryClient,
  deletedId: number,
): Promise<void> {
  client.removeQueries({ queryKey: queryKeys.customCBLs.detail(deletedId), exact: true })
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true })
  await invalidateReadingEligibility(client)
}
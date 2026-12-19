import { refreshIssueAffinity } from './affinityCacheEffects'
import type { QueryClient } from '@tanstack/react-query'
import type { CustomCBL, ReplacementUndoSnapshot } from '../services/api-custom-cbl'
import { queryKeys } from './queryKeys'
import { invalidateAfterQueueMovement, invalidateReadingEligibility } from './cacheEffects'
import { invalidateIssueCards } from './issueCardsCacheEffects'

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

/**
 * Refresh Reading List surfaces after another tab renames or re-formats a
 * Thread (#5862).
 *
 * The editor seeds its draft from `customCBLs.detail` and the guide reader
 * renders `customCBLs.reader`. Issue rows additionally prefer the cached
 * batched IssueCard `thread_title` over the list entry's `series_name`
 * (`ComicIssueCard`, `ReadingListEntryCard`), so the card projection must be
 * refreshed too or the old title survives on every row even after the list
 * itself is current. Cancel in-flight reads first so a request that started
 * before the remote rename cannot be reused as fresh data.
 */
export async function invalidateReadingListsAfterCrossTabChange(
  client: QueryClient,
): Promise<void> {
  void refreshIssueAffinity(client)
  await Promise.all([
    client.cancelQueries({ queryKey: queryKeys.customCBLs.all }),
    client.cancelQueries({ queryKey: queryKeys.issueCards.all }),
  ])
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.all })
  await invalidateIssueCards(client)
}

/**
 * Refresh the release-subscription surfaces for one Reading List after a
 * follow, enable/disable, or removal.
 */
export async function invalidateReleaseSubscriptions(
  client: QueryClient,
  listId: number,
): Promise<void> {
  await Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.releaseSubscriptions.sources(listId) }),
    client.invalidateQueries({ queryKey: queryKeys.releaseSubscriptions.candidates(listId) }),
    client.invalidateQueries({ queryKey: queryKeys.releaseSubscriptions.syncStatus() }),
  ])
}

/**
 * Apply a successful source-linked CBL adoption to the cache (#4023).
 *
 * The commit writes the canonical Reading List and its entries in one
 * transaction; there is no Plan destination or Plan cache to seed.
 */
export async function applyCommittedCblAdoption(
  client: QueryClient,
  listId: number,
): Promise<void> {
  void refreshIssueAffinity(client)
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.detail(listId) })
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.list(), exact: true })
  await invalidateAfterQueueMovement(client)
}

/** Refetch one shared Reading List definition, e.g. after discarding a stale draft (#6291). */
export async function refreshSharedDefinition(client: QueryClient, definitionId: number): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.customCBLs.definition(definitionId), exact: true })
}

export function invalidateAllReleaseSubscriptions(client: QueryClient): Promise<void> {
  return client.invalidateQueries({ queryKey: queryKeys.releaseSubscriptions.all })
}

/* customCBLs query keys (#6897): kept beside queryKeys.ts so customCBLs changes edit only this file. */

import { normalizedSearch } from './keyNormalization'

export const customCblKeys = {
  definitions: ['customCBLs', 'definitions'] as const,
  overlaps: (id: number) => ['customCBLs', 'overlaps', id] as const,
  definition: (id: number) => ['customCBLs', 'definitions', id] as const,
  /** Exact-ID shared-definition resolution for one owned participation (#6943). */
  sharedDefinitionForList: (listId: number) => ['customCBLs', 'sharedDefinitionForList', listId] as const,
  readers: () => ['customCBLs', 'reader'] as const,
  reader: (id: number) => ['customCBLs', 'reader', id] as const,
  all: ['customCBLs'] as const,
  list: () => ['customCBLs', 'list'] as const,
  detail: (listId: number) => ['customCBLs', 'detail', listId] as const,
  replacementPreview: (listId: number, sourceId: number) => ['customCBLs', 'replacementPreview', listId, sourceId] as const,
  /** Committed replacement Undo token, keyed by the exact owned list ID. */
  replacementUndo: (listId: number) => ['customCBLs', 'replacementUndo', listId] as const,
  issueSearch: (query: string) =>
    ['customCBLs', 'issueSearch', normalizedSearch(query)] as const,
  /**
   * Canonical key for a batched membership check: which requested threads
   * appear in any other owned reading list, scoped to the member set.
   */
  threadMemberships: (threadIds: number[], excludeListId?: number) =>
    [
      'customCBLs',
      'thread-memberships',
      [...new Set(threadIds)].sort((a, b) => a - b),
      excludeListId ?? null,
    ] as const,
  /** Read-only abandonment preview for one owned list (scoped to the exact list). */
  abandonmentPreview: (listId: number) =>
    ['customCBLs', 'abandonment-preview', listId] as const,
  /** Abandonment operations for one owned list, newest first. */
  abandonments: (listId: number) =>
    ['customCBLs', 'abandonments', listId] as const,
}

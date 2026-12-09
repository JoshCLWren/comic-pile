import { useQuery } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'
import { customCBLApi } from '../services/api-custom-cbl'
import { parseReplacementUndoSnapshot } from '../utils/cblAdoptionOwnership'

/**
 * Read the latest durable replacement Undo token for one exact owned Reading List.
 *
 * A cached token is useful while the server lookup is in flight, but every mount
 * revalidates it. Malformed and cross-list values are never exposed to callers.
 *
 * @param listId - Exact owned Reading List ID, or null when no list is selected.
 * @returns The list-scoped Undo snapshot query.
 */
export function useReplacementUndoSnapshot(listId: number | null) {
  return useQuery({
    queryKey: queryKeys.customCBLs.replacementUndo(listId ?? 0),
    queryFn: () => {
      if (listId === null) return Promise.resolve(null)
      return customCBLApi.replacementUndoSnapshot(listId)
    },
    enabled: listId !== null,
    initialData: null,
    staleTime: 0,
    refetchOnMount: 'always',
    select: (value) => {
      const snapshot = parseReplacementUndoSnapshot(value)
      return snapshot?.listId === listId ? snapshot : null
    },
  })
}

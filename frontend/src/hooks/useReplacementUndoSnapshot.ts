import { useMemo } from 'react'
import { useQuery } from '@tanstack/react-query'
import { queryKeys } from '../query/queryKeys'
import {
  customCBLApi,
  type ReplacementUndoSnapshot,
} from '../services/api-custom-cbl'
import { parseReplacementUndoSnapshot } from '../utils/cblAdoptionOwnership'

/**
 * Restore the replacement Undo token for one exact Reading List from durable
 * server state.
 *
 * The token used to live only in an in-memory TanStack cache entry, so a reload
 * or a route remount after cache collection lost an Undo whose server snapshot
 * still existed. The lookup returns null once a newer save advances the list
 * version, after Undo consumes the snapshot, or after the list is deleted. The
 * token is scoped to this exact list id, so a same-named other list is never
 * adopted.
 *
 * @param selectedId - Exact owned Reading List ID, or null before one is chosen.
 * @returns The still-valid Undo token, or null when nothing is reversible.
 */
export function useReplacementUndoSnapshot(
  selectedId: number | null,
): ReplacementUndoSnapshot | null {
  const query = useQuery({
    queryKey: selectedId !== null
      ? queryKeys.customCBLs.replacementUndo(selectedId)
      : queryKeys.customCBLs.replacementUndo(0),
    queryFn: () => {
      if (selectedId === null) throw new Error('Choose a custom CBL first.')
      return customCBLApi.replacementUndoSnapshot(selectedId)
    },
    enabled: selectedId !== null,
    // A just-committed replacement writes this key directly, so always confirm
    // it against the server when the editor opens.
    staleTime: 0,
    retry: false,
  })
  const snapshot = useMemo(
    () => parseReplacementUndoSnapshot(query.data),
    [query.data],
  )
  return snapshot?.listId === selectedId ? snapshot : null
}

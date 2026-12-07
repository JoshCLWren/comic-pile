import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'
import type {
  ReplacementUndoAvailability,
  ReplacementUndoSnapshot,
} from '../services/api-custom-cbl'

/**
 * Cache effects for Reading List replacement Undo.
 *
 * A committed replacement owns two related cache entries: the browser-only
 * snapshot token used for the immediate Undo action, and the server-reported
 * availability that survives a reload or navigation (#6333).
 */

/** Cache (or clear with null) one exact list's replacement Undo token. */
export function setReplacementUndoSnapshot(
  client: QueryClient,
  listId: number,
  snapshot: ReplacementUndoSnapshot | null,
): void {
  const key = queryKeys.customCBLs.replacementUndo(listId)
  if (snapshot) client.setQueryData(key, snapshot)
  else client.removeQueries({ queryKey: key, exact: true })
}

/** Cache (or clear with null) the server-reported replacement Undo availability. */
export function setReplacementUndoAvailability(
  client: QueryClient,
  listId: number,
  availability: ReplacementUndoAvailability | null,
): void {
  client.setQueryData(
    queryKeys.customCBLs.replacementUndoAvailability(listId),
    availability,
  )
}

/** Re-read the server snapshot availability after a committed replacement. */
export async function invalidateReplacementUndoAvailability(
  client: QueryClient,
  listId: number,
): Promise<void> {
  await client.invalidateQueries({
    queryKey: queryKeys.customCBLs.replacementUndoAvailability(listId),
  })
}

/** Clear both the local token and the server availability for one list. */
export function clearReplacementUndo(client: QueryClient, listId: number): void {
  setReplacementUndoSnapshot(client, listId, null)
  setReplacementUndoAvailability(client, listId, null)
}

import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Publish the Roll state an undone rating leaves behind before the refresh
 * lands (#6026).
 *
 * The rating's below-threshold browser snooze is removed from the cookie by
 * the undo handler, and the Snoozed shelf derives from that cookie, so it
 * corrects on the next render. The remaining optimistic correction is the
 * session last-read projection: the rating it names no longer exists, so the
 * cached last-read record is cleared immediately. The caller still
 * invalidates the scoped Roll resources afterwards, so the next read
 * reconciles with the server.
 *
 * @param client - The app QueryClient.
 * @param threadId - Series whose rating was undone and whose snooze was lifted.
 */
export function applyUndoneRollRating(client: QueryClient, threadId: number): void {
  void threadId
  client.setQueryData(queryKeys.roll.lastRead(), null)
}

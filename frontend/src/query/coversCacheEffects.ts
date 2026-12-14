import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Covers cache effects (#6897). Moved out of the central
 * cacheEffects.ts so covers changes edit only this file; behaviour, keys and
 * invalidation scope are unchanged.
 */

/**
 * Remember one exact provider cover URL for an issue (#6111).
 *
 * Any card projection that already loaded the cover can seed this cache-only
 * entry; later compact surfaces read it instead of re-requesting the card.
 * An absent URL never overwrites a cover loaded earlier in the session.
 *
 * @param client - The app QueryClient.
 * @param issueId - Canonical owned issue id.
 * @param coverUrl - Exact provider URL carried by the loaded card.
 */
export function rememberIssueCover(
  client: QueryClient,
  issueId: number,
  coverUrl: string | null | undefined,
): void {
  if (!Number.isInteger(issueId) || issueId <= 0 || !coverUrl) return
  client.setQueryData(queryKeys.covers.issue(issueId), coverUrl)
}
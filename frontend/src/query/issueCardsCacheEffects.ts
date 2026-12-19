import type { QueryClient } from '@tanstack/react-query'
import { queryKeys } from './queryKeys'

/**
 * Issue-card cache effects (#6897). Kept beside queryKeys.ts / issueCardsKeys.ts
 * so issueCards changes edit only the issueCards files; behaviour and
 * invalidation scope are unchanged. `applyIssueCardMutation` stays in
 * cacheEffects.ts because it is a cross-domain orchestrator (thread progress
 * plus reader-progress, crossover, CBL-source and creator invalidations).
 */

/**
 * Refresh every batched issue-card projection after the mapping state of one
 * issue changes, so the confirmed mapping, provider CDN cover and mapped
 * badge re-render on every appearance of the same canonical issue without a
 * full-page reload (#4444/#4450).
 */
export async function invalidateIssueCards(client: QueryClient): Promise<void> {
  await client.invalidateQueries({ queryKey: queryKeys.issueCards.all })
}

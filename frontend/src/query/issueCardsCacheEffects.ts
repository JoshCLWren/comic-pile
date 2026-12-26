import type { QueryClient } from '@tanstack/react-query'
import type { Thread } from '../types'
import type { IssueCard, IssueReadRateResponse } from '../services/issueCardsApi'
import { queryKeys } from './queryKeys'
import { invalidateAfterReaderProgress } from './readingProgressCacheEffects'

/**
 * Issue-card cache effects (#6897/#7422). Kept beside queryKeys.ts /
 * issueCardsKeys.ts so issueCards changes edit only the issueCards files;
 * behaviour and invalidation scope are unchanged. `applyIssueCardMutation`
 * lives here too and orchestrates the cross-domain direct-read pass (thread
 * progress plus reader-progress, CBL-source and creator invalidations).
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

/** Replace one card in every cached issue-card list that already holds it. */
function replaceCachedCard(client: QueryClient, updated: IssueCard): void {
  for (const [key, value] of client.getQueriesData<IssueCard[]>({ queryKey: queryKeys.issueCards.all })) {
    if (!Array.isArray(value)) continue
    const index = value.findIndex((card) => card.issue_id === updated.issue_id)
    if (index === -1) continue
    const next = value.slice()
    next[index] = updated
    client.setQueryData(key, next)
  }
}

/**
 * Reconcile every cache a direct issue read/rate touches (#4444).
 * The confirmed card replaces the stale card in place, so duplicated
 * appearances of the same issue agree immediately; thread progress is
 * merged into the detail/summary caches without clobbering unrelated
 * thread metadata; then the shared eligibility invalidation refreshes
 * Thread, CBL/List/Plan, Queue, Roll and History reads.
 *
 * A committed rating can reorder the Queue (liked-line promotion, blocked
 * grouping), so the paginated Queue loader is reset rather than refetched
 * through its pre-mutation cursors (#933, #7627). Reads that wrote no rating
 * keep ordinary invalidation semantics.
 */
export async function applyIssueCardMutation(
  client: QueryClient,
  response: IssueReadRateResponse,
): Promise<void> {
  replaceCachedCard(client, response.issue)
  const progress = response.thread
  const mergeProgress = (cached: Thread | undefined): Thread | undefined => {
    if (!cached) return undefined
    // SAFETY: the native direct-read response always returns a valid Thread status string.
    return {
      ...cached,
      issues_remaining: progress.issues_remaining,
      status: progress.status as Thread['status'],
      last_rating: progress.last_rating !== undefined ? progress.last_rating : cached.last_rating ?? null,
      reading_progress: progress.reading_progress !== undefined ? progress.reading_progress : cached.reading_progress ?? null,
      next_unread_issue_id: progress.next_unread_issue_id ?? null,
    }
  }
  const cachedDetail = client.getQueryData<Thread>(queryKeys.thread.detail(progress.thread_id))
  if (cachedDetail) {
    client.setQueryData<Thread>(queryKeys.thread.detail(progress.thread_id), mergeProgress(cachedDetail))
  }
  const cachedSummary = client.getQueryData<Thread>(queryKeys.thread.summary(progress.thread_id))
  if (cachedSummary) {
    client.setQueryData<Thread>(queryKeys.thread.summary(progress.thread_id), mergeProgress(cachedSummary))
  }
  await Promise.all([
    invalidateAfterReaderProgress(client, { resetQueuePages: response.rating_event_created }),
    // CBL adoption previews render the read label,
    // progress and Next Up from their own parent queries, which none of the
    // reader-progress prefixes above cover. Refresh them so a direct read on
    // one of the new #4445 controls cannot leave those rows stale (#4445).
    // Invalidating a preview refetches its server projection but leaves the
    // reader's local checklist decisions untouched (same content_hash).
    client.invalidateQueries({ queryKey: queryKeys.cblSources.previewAll() }),
    // Creator ratings, averages, comparison breakdowns and issue evidence are
    // derived from saved ratings; keep them coherent with the shared card.
    client.invalidateQueries({ queryKey: queryKeys.creator.all }),
    client.invalidateQueries({ queryKey: queryKeys.creators.all }),
  ])
}

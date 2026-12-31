/* roll query keys (#6897): kept beside queryKeys.ts so roll changes edit only this file. */

export const rollKeys = {
  all: ['roll'] as const,
  dieState: () => ['roll', 'die-state'] as const,
  blockedPoolThreads: () => ['roll', 'blocked-pool-threads'] as const,
  /**
   * Cache-only timestamp of the latest committed die write (offer, snooze,
   * die command, reset, unsnooze). A pool projection fetched before it
   * describes the pre-write pool and must not be shown as current (#6029).
   */
  committedWriteAt: () => ['roll', 'committed-write-at'] as const,
  /**
   * Timestamp of the latest committed write that leaves the pool unchanged
   * (a plain roll with no passed series). Only that write may reuse the last
   * ready faces while its reads refresh; snoozes, die changes and other pool
   * writes must withhold them (#6029/#6107).
   */
  silentRefreshAt: () => ['roll', 'silent-refresh-at'] as const,
  /**
   * The one canonical eligible-pool key (#7492).
   *
   * The browser snooze list is an input read when the request is made, not
   * part of the key identity: a snooze used to move the observer to a second
   * key while the invalidation of the old one was still refetching it, so each
   * roll fired the same endpoint twice. One key also means two consumers can
   * never mount two observers for the same pool.
   */
  eligibleIssueIdsAll: () => ['roll', 'eligible-issue-ids'] as const,
  /** Saved reader-owned Roll tag filters (#6512). */
  tagFilters: () => ['roll', 'tag-filters'] as const,
  /** Representative series covers for the bounded Roll snooze shelf. */
  snoozedSeriesCovers: (threadIds: readonly number[]) =>
    ['roll', 'snoozed-series-covers', [...new Set(threadIds)].sort((a, b) => a - b)] as const,
  issueCards: (issueIds: readonly number[]) =>
    ['roll', 'issue-cards', [...new Set(issueIds)]] as const,
  /**
   * Prefix of every scoped issue-card batch. The visible batch changes with
   * the eligible pool, so invalidation must span every exact id list.
   */
  issueCardsAll: () => ['roll', 'issue-cards'] as const,
  /**
   * Canonical session-scoped last-read cache (issue #2720). A successful
   * rate seeds it synchronously from the mutation response's
   * `roll_reconciliation.last_read` — before the authoritative bootstrap
   * refresh lands — and a later rating replaces it in place. It is a
   * cache-only projection of the v2 `last_read` contract, so a normal v2
   * bootstrap invalidation may refresh the authoritative value afterward
   * without clobbering a newer rate.
   */
  lastRead: () => ['roll', 'last-read'] as const,
  /**
   * Cache-only result screen data of one offered issue (#7511). A successful
   * offer seeds it from the response's `result_view`, so the result screen
   * renders without another request. Nothing fetches this key.
   */
  resultView: (issueId: number) => ['roll', 'result-view', issueId] as const,
  /**
   * Eligible Read Next continuation for one exact rated issue (#8337).
   * Keyed by the rated issue so a new rating never reuses the previous
   * popup's destination, and Undo clearing the popup leaves no stale
   * continuation on screen.
   */
  readNext: (ratedIssueId: number) => ['roll', 'read-next', ratedIssueId] as const,
}

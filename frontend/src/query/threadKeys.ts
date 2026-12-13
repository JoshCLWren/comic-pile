/* thread query keys (#6897): kept beside queryKeys.ts so thread changes edit only this file. */

export interface ThreadIssuePageKeyOptions {
  pageToken?: string | null
  pageSize: number
  status?: 'read' | 'unread'
}

export const threadKeys = {
  all: ['thread'] as const,
  /**
   * Canonical prefix for advisory possible-existing-volume checks (#3612).
   *
   * The prefix is the invalidation boundary: creating, renaming, or deleting
   * a series changes which existing editions the Add Series and Edit/Rename
   * forms should warn about.
   */
  duplicateChecks: () => ['thread', 'potential-duplicates'] as const,
  /** One advisory lookup, keyed by the normalized candidate identity. */
  potentialDuplicates: (params: {
    title: string
    comicvine_volume_id?: number
    exclude_thread_id?: number
  }) =>
    [
      'thread',
      'potential-duplicates',
      {
        title: params.title.trim(),
        comicvine_volume_id: params.comicvine_volume_id ?? null,
        exclude_thread_id: params.exclude_thread_id ?? null,
      },
    ] as const,
  list: () => ['thread', 'list'] as const,
  summaries: () => ['thread', 'summary'] as const,
  summary: (threadId: number) => ['thread', 'summary', threadId] as const,
  details: () => ['thread', 'detail'] as const,
  detail: (threadId: number) => ['thread', 'detail', threadId] as const,
  issuePages: (threadId: number) => ['thread', threadId, 'issues'] as const,
  /** Read-only, exact owned-issue entry points shared by Queue and Roll. */
  nextUnreadIssue: (threadId: number) => ['thread', threadId, 'issues', 'next-unread'] as const,
  manualIssue: (issueId: number) => ['thread', 'manual-issue', issueId] as const,
  directReadBrowse: (threadId: number) => ['thread', threadId, 'issues', 'manual-browse'] as const,
  /**
   * Canonical prefix for status-filtered paged issue reads. The filter is
   * appended as `{ status }` so each filter owns a distinct page cursor.
   */
  issuePagesPaged: (threadId: number) =>
    ['thread', threadId, 'issues', 'paged'] as const,
  /** Canonical key for the all-pages-drained issue array (IssueToggleList). */
  issuePagesAll: (threadId: number) =>
    ['thread', threadId, 'issues', 'all'] as const,
  /**
   * Canonical key for the bulk per-issue ComicVine creator-credits read
   * that serves the thread issue list's creator column (#3461). Kept out
   * of the `issuePages` prefix so page-shape cache updates never touch it.
   */
  issueCreators: (threadId: number) =>
    ['thread', threadId, 'issue-creators'] as const,
  issuePage: (
    threadId: number,
    { pageToken, pageSize, status }: ThreadIssuePageKeyOptions,
  ) =>
    [
      'thread',
      threadId,
      'issues',
      {
        pageToken: pageToken ?? null,
        pageSize,
        status: status ?? null,
      },
    ] as const,
}

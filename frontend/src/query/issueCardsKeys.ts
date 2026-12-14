/* issueCards query keys (#6897): kept beside queryKeys.ts so issueCards changes edit only this file. */

export const issueCardsKeys = {
  /**
   * Owner-scoped issue-card projections (#4443/#4444). The key carries the
   * sorted, deduplicated visible issue ids so every mount point with the same
   * visible set shares one bounded batch instead of one request per row.
   */
  all: ['issueCards'] as const,
  list: (issueIds: number[]) =>
    ['issueCards', 'list', [...new Set(issueIds)].sort((a, b) => a - b)] as const,
}

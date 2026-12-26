/* tags query keys (#6897): kept beside queryKeys.ts so tags changes edit only this file. */

import { normalizedSearch } from './keyNormalization'

export const tagsKeys = {
  all: ['tags'] as const,
  /**
   * Canonical tag list key. `search` is normalized to a trimmed value (or
   * `null` when empty) so the inline picker always hashes one stable key.
   */
  list: (search?: string) => ['tags', 'list', normalizedSearch(search)] as const,
  detail: (tagId: number) => ['tags', 'detail', tagId] as const,
  usage: (tagId: number) => ['tags', 'usage', tagId] as const,
  /**
   * Tag metadata view page. It sits under the `tags` prefix so assignment
   * mutations refresh an open insights dialog with every other tag read.
   */
  insights: (tagId: number, limit: number, cursor: string | null) =>
    ['tags', 'insights', tagId, limit, cursor] as const,
  /**
   * Canonical effective-tags key per target. Effective tags union direct
   * assignments with every inherited parent path (issue #3031); the key is
   * stable per target so assignment mutations can invalidate precisely.
   */
  effective: (targetType: string, targetId: number) =>
    ['tags', 'effective', targetType, targetId] as const,
  /**
   * Canonical bulk effective-tags key for every issue in one thread
   * (issue #3422). It sits under the `tags` prefix so
   * `invalidateAfterTagMutation` refreshes row chips alongside every other
   * effective-tags read.
   */
  effectiveForThreadIssues: (threadId: number) =>
    ['tags', 'effective', 'thread', threadId, 'issues'] as const,
}
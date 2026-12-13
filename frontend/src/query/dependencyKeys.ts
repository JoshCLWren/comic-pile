/* dependencies query keys (#6897): kept beside queryKeys.ts so dependencies changes edit only this file. */

import { normalizedSearch } from './keyNormalization'

export const dependencyKeys = {
  all: ['dependencies'] as const,
  readingBoundaries: (threadIds: number[]) =>
    ['dependencies', 'reading-boundaries', [...new Set(threadIds)].sort((a, b) => a - b)] as const,
  readingBoundariesAll: () => ['dependencies', 'reading-boundaries'] as const,
  readingBoundaryEvaluator: () => ['dependencies', 'reading-boundary-evaluator'] as const,
  blockingBatchAll: () => ['dependencies', 'blocking-batch'] as const,
  list: () => ['dependencies', 'list'] as const,
  forThread: (threadId: number) => ['dependencies', 'thread', threadId] as const,
  blocking: (threadId: number) => ['dependencies', 'blocking', threadId] as const,
  blockingBatch: (threadIds: number[]) =>
    ['dependencies', 'blocking-batch', [...threadIds].sort((a, b) => a - b)] as const,
  connected: (threadId: number) => ['dependencies', 'connected', threadId] as const,
  search: (query: string) => ['dependencies', 'search', normalizedSearch(query)] as const,
  issues: (threadId: number) => ['dependencies', 'issues', threadId] as const,
  /** One bounded upstream walk for a blocked browser-owned pending issue (#6496). */
  recoveryGraph: (issueId: number) => ['dependencies', 'recovery-graph', issueId] as const,
}

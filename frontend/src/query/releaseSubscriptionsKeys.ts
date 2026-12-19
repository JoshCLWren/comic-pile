/* Reading List release-subscription query keys, kept beside queryKeys.ts (#6897). */

export const releaseSubscriptionsKeys = {
  all: ['releaseSubscriptions'] as const,
  sources: (listId: number) => ['releaseSubscriptions', 'sources', listId] as const,
  candidates: (listId: number) =>
    ['releaseSubscriptions', 'candidates', listId] as const,
  syncStatus: () => ['releaseSubscriptions', 'syncStatus'] as const,
  threadFollow: (threadId: number) =>
    ['releaseSubscriptions', 'threadFollow', threadId] as const,
}

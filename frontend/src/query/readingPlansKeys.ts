/* readingPlans query keys (#6897): kept beside queryKeys.ts so readingPlans changes edit only this file. */

export const readingPlansKeys = {
  all: ['readingPlans'] as const,
  list: () => ['readingPlans', 'list'] as const,
  detail: (planId: number) => ['readingPlans', 'detail', planId] as const,
  reader: (planId: number) => ['readingPlans', 'reader', planId] as const,
  recovery: (planId: number) => ['readingPlans', 'recovery', planId] as const,
  releaseSources: (planId: number) =>
    ['readingPlans', 'release-sources', planId] as const,
}
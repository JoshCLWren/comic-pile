/* crossover query keys (#6897): kept beside queryKeys.ts so crossover changes edit only this file. */

export const crossoverKeys = {
  all: ['crossover'] as const,
  list: () => ['crossover', 'list'] as const,
  detail: (groupId: number) => ['crossover', 'detail', groupId] as const,
  groups: (threadIds: number[]) =>
    ['crossover', 'groups', [...threadIds].sort((a, b) => a - b)] as const,
  issues: (threadId: number) => ['crossover', 'issues', threadId] as const,
}
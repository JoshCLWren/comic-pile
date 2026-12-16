/* affinity query keys (#7023): kept beside queryKeys.ts so affinity changes edit only this file. */

export const affinityKeys = {
  all: ['affinity'] as const,
  detail: (issueId: number, readerId?: number) => ['affinity', issueId, readerId] as const,
}

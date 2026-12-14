/* covers query keys (#6897): kept beside queryKeys.ts so covers changes edit only this file. */

export const coversKeys = {
  all: ['covers'] as const,
  ambient: (ownerId: number) => ['covers', 'ambient', ownerId] as const,
  issue: (issueId: number) => ['covers', 'issue', issueId] as const,
}
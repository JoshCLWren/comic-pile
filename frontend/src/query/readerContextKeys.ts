/* readerContext query keys (#6897): kept beside queryKeys.ts so readerContext changes edit only this file. */

export const readerContextKeys = {
  all: ['readerContext'] as const,
  detail: (issueId: number) => ['readerContext', issueId] as const,
}

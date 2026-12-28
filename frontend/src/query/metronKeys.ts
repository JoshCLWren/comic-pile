/* Metron fact query keys (#7808): colocated with queryKeys.ts so Metron changes edit only this file. */

export const metronKeys = {
  all: ['metron'] as const,
  issueFacts: (issueId: number) => ['metron', 'issueFacts', issueId] as const,
}

/* undo query keys (#6897): kept beside queryKeys.ts so undo changes edit only this file. */

export const undoKeys = {
  all: ['undo'] as const,
  snapshots: (sessionId: number | string) =>
    ['undo', 'snapshots', sessionId] as const,
}

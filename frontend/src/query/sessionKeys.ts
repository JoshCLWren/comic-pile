/* session query keys (#6897): kept beside queryKeys.ts so session changes edit only this file. */

export const sessionKeys = {
  all: ['session'] as const,
  /**
   * Legacy session cache keyspace, kept only until the session-keyed
   * undo removal (#3230) drops it. The read-only session collection it
   * once described was retired in #5886 and must not be called again;
   * the cursor stays in `pageParam` and never in the key.
   */
  list: ({ pageSize }: { pageSize: number }) =>
    ['session', 'list', { pageSize }] as const,
  detail: (sessionId: number) => ['session', 'detail', sessionId] as const,
  /**
   * Canonical session snapshot list key. The session detail page and the
   * Roll undo list read the same snapshot rows, so every snapshot-changing
   * mutation invalidates this space and `undo.all` together.
   */
  snapshots: (sessionId: number | string) =>
    ['session', 'snapshots', sessionId] as const,
  /** Prefix of every session snapshot list, for scanning invalidations. */
  snapshotsAll: () => ['session', 'snapshots'] as const,
}

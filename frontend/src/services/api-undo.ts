import { defaultHttpClient, type HttpClient } from './httpClient'

/**
 * Build the undo service bound to an HTTP client.
 *
 * The exact-correction restore is keyed by its operation/snapshot identity, not
 * by a reading session (#3230). The read-only snapshot listing was retired with
 * the session reads in #5886.
 *
 * @param client - HTTP transport used for every undo request.
 * @returns The undo API bound to `client`.
 */
export function createUndoApi(client: HttpClient) {
  return {
    undo: (snapshotId: number | string) =>
      client.post<void>(`/v2/undo/snapshots/${snapshotId}/restore`),
  }
}

export const undoApi = createUndoApi(defaultHttpClient())

import { defaultHttpClient, type HttpClient } from './httpClient'

/**
 * Build the undo service bound to an HTTP client.
 *
 * Only the issue-create undo restore remains; the read-only snapshot listing
 * was retired with the session reads in #5886.
 *
 * @param client - HTTP transport used for every undo request.
 * @returns The undo API bound to `client`.
 */
export function createUndoApi(client: HttpClient) {
  return {
    undo: (sessionId: number | string, snapshotId: number | string) =>
      client.post<void>(`/v2/undo/${sessionId}/snapshots/${snapshotId}/restore`),
  }
}

export const undoApi = createUndoApi(defaultHttpClient())

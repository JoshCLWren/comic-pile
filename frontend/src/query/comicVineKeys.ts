/* comicVine query keys (#6897): kept beside queryKeys.ts so comicVine changes edit only this file. */

import { normalizedSearch } from './keyNormalization'

export const comicVineKeys = {
  all: ['comicVine'] as const,
  issueIntelligence: (issueId: number) =>
    ['comicVine', 'issueIntelligence', issueId] as const,
  issueIdentity: (issueId: number) =>
    ['comicVine', 'issueIdentity', issueId] as const,
  seriesMappingPreview: (
    originIssueId: number,
    provider: string,
    providerSeriesExternalId: string,
  ) =>
    [
      'comicVine',
      'seriesMappingPreview',
      { originIssueId, provider, providerSeriesExternalId },
    ] as const,
  /**
   * Canonical key for the anchor issue a thread-level Map series repair (issue
   * #2773) derives from the thread's own issues. It is read only while the
   * repair dialog is open, so Queue rendering never pays per-card issue fetches.
   */
  queueSeriesOrigin: (threadId: number) => ['comicVine', 'queueSeriesOrigin', threadId] as const,
  /**
   * Server truth about whether the caller already owns one ComicVine volume.
   * The add-series dialog reads it while the confirm step is open to choose
   * between "already in your queue" and "creates a new series" copy (#3854),
   * so an import must invalidate it whenever it changes that answer.
   */
  importStatus: (volumeId: number) => ['comicVine', 'importStatus', volumeId] as const,
  /** ComicVine series search; `offset` stays in `pageParam` so pagination is stable. */
  search: (query: string, pageSize: number, issueId?: number) =>
    ['comicVine', 'series', 'search', normalizedSearch(query), { pageSize, issueId: issueId ?? null }] as const,
  page: (query: string, offset: number, pageSize: number) =>
    ['comicVine', 'series', 'search', normalizedSearch(query), { offset, pageSize }] as const,
}

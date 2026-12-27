/* cblSources query keys (#6897): kept beside queryKeys.ts so cblSources changes edit only this file. */

import { normalizedSearch } from './keyNormalization'

export const cblSourcesKeys = {
  all: ['cblSources'] as const,
  search: (query: string) => ['cblSources', 'search', normalizedSearch(query)] as const,
  /** One folder/search page of the shared catalog, addressed by stable params. */
  browse: (folder: string, query: string, page: number, pageToken?: string) =>
    ['cblSources', 'browse', folder, normalizedSearch(query), page, pageToken ?? null] as const,
  detail: (listId: number, limit: number) =>
    ['cblSources', 'detail', listId, limit] as const,
  comicvineIssue: (comicvineIssueId: string) =>
    ['cblSources', 'comicvineIssue', comicvineIssueId] as const,
  comparison: (comicvineIssueIds: string[]) =>
    ['cblSources', 'comparison', comicvineIssueIds] as const,
  readingListCandidates: (listId: number) =>
    ['cblSources', 'readingListCandidates', listId] as const,
  preview: (listId: number) => ['cblSources', 'preview', listId] as const,
  /** The reader's existing lists related to one source (#6946). */
  readingListRelationships: (sourceId: number) =>
    ['cblSources', 'readingListRelationships', sourceId] as const,
  /** Fresh existing-plan collision check for one source's adoption decision. */
  adoptionTargets: (listId: number) => ['cblSources', 'adoptionTargets', listId] as const,
  /** All CBL adoption previews; a direct read/rate changes their row labels. */
  previewAll: () => ['cblSources', 'preview'] as const,
  adoptionPlan: (
    listId: number,
    seriesDecisions: Record<string, boolean>,
    entryDecisions: Record<string, boolean>,
  ) => [
    'cblSources',
    'adoptionPlan',
    listId,
    Object.entries(seriesDecisions).sort(([a], [b]) => a.localeCompare(b)),
    Object.entries(entryDecisions).sort(([a], [b]) => a.localeCompare(b)),
  ] as const,
}
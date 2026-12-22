/* search query keys (#6897): kept beside queryKeys.ts so search changes edit only this file. */

import { normalizedSearch } from './keyNormalization'

const readingListsRoot = ['search', 'reading-lists'] as const

/** Collection search: `['search', <category>, normalizedTerm]`, one shared namespace. */
export const searchKeys = {
  all: ['search'] as const,
  threads: (scope: 'active' | 'completed', term: string) =>
    ['search', 'threads', scope, normalizedSearch(term)] as const,
  readingListsAll: () => readingListsRoot,
  readingLists: (term: string) => [...readingListsRoot, normalizedSearch(term)] as const,
  creators: (term: string) => ['search', 'creators', normalizedSearch(term)] as const,
  /**
   * Term-independent creator directory page for collection search. The list
   * endpoint has no term filter that matches the in-memory hit test, so one
   * cached read serves every debounced term instead of repeating an identical
   * request per term (#7620).
   */
  creatorsAll: () => ['search', 'creators'] as const,
}

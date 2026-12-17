/* search query keys (#6897): kept beside queryKeys.ts so search changes edit only this file. */

import { normalizedSearch } from './keyNormalization'

/** Collection search: `['search', <category>, normalizedTerm]`, one shared namespace. */
export const searchKeys = {
  all: ['search'] as const,
  threads: (scope: 'active' | 'completed', term: string) =>
    ['search', 'threads', scope, normalizedSearch(term)] as const,
  readingLists: (term: string) => ['search', 'reading-lists', normalizedSearch(term)] as const,
  creators: (term: string) => ['search', 'creators', normalizedSearch(term)] as const,
}
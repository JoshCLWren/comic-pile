/**
 * Query keys for the read-only #5959 library/facet discovery surface.
 *
 * These live beside `queryKeys.ts` because that module is at its enforced file
 * size cap; they follow the same canonical, token-free key shape.
 */

/** Normalized #5959 library/facet filters; the page token never enters the key. */
export interface LibrarySearchKeyOptions {
  q?: string
  scope: 'library' | 'queue'
  tag?: string
  character?: string
  team?: string
  creator?: string
  story_arc?: string
  pageToken?: string | null
}

function normalizedSearch(search?: string): string | null {
  const value = search?.trim()
  return value ? value : null
}

export const librarySearchKeys = {
  all: ['library-search'] as const,
  facets: (q?: string) =>
    ['library-search', 'facets', { q: normalizedSearch(q) }] as const,
  list: ({ q, scope, tag, character, team, creator, story_arc }: LibrarySearchKeyOptions) =>
    [
      'library-search',
      'search',
      {
        q: normalizedSearch(q),
        scope,
        tag: tag || null,
        character: character || null,
        team: team || null,
        creator: creator || null,
        story_arc: story_arc || null,
      },
    ] as const,
  page: ({ pageToken, ...filters }: LibrarySearchKeyOptions) =>
    [...librarySearchKeys.list(filters), pageToken ?? null] as const,
}

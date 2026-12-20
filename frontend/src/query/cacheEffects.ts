/**
 * Centralized cache effects for all React Query mutations in ComicPile.
 *
 * ALL cache writes, invalidations, and optimistic updates must use these helpers
 * or the sibling domain effect files in this directory, one per query-key area
 * (`sessionCacheEffects.ts`, `outageCacheEffects.ts`,
 * `dependenciesCacheEffects.ts`, `threadCacheEffects.ts`,
 * `queueCacheEffects.ts`, `readingProgressCacheEffects.ts`,
 * `readingGraphCacheEffects.ts`, `undoCacheEffects.ts`,
 * `rollCacheEffects.ts`, `tagCacheEffects.ts`, `tagsCacheEffects.ts`,
 * `coversCacheEffects.ts`, `customCblCacheEffects.ts`,
 * `creatorsCacheEffects.ts`, `comicVineCacheEffects.ts`,
 * `issueCardsCacheEffects.ts`, ...; #6897/#7422). Direct calls to
 * `setQueryData`, `invalidateQueries`, or `removeQueries` outside the query
 * layer are prohibited in production code.
 *
 * This module is a thin re-export shim. New per-area effects must land in the
 * area's own `*CacheEffects.ts` file beside its query keys.
 *
 * Intentional exceptions:
 *   when external events occur. This is explicitly documented and justified by the
 *   real-time nature of the reconciliation system.
 */

export * from './coversCacheEffects'
export * from './customCblCacheEffects'
export * from './tagsCacheEffects'
export * from './creatorsCacheEffects'
export * from './comicVineCacheEffects'
export * from './issueCardsCacheEffects'
export * from './sessionCacheEffects'
export * from './outageCacheEffects'
export * from './dependenciesCacheEffects'
export * from './threadCacheEffects'
export * from './queueCacheEffects'
export * from './readingProgressCacheEffects'
export * from './readingGraphCacheEffects'
export * from './undoCacheEffects'

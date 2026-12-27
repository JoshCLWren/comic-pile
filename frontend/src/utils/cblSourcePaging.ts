import type { CBLSourceListDetail } from '../services/api-cbl-sources'

/** One bounded page of source occurrences. */
export const CBL_SOURCE_PAGE_SIZE = 200

/**
 * Next inclusive position cursor for one bounded page.
 *
 * `entries_offset` is an inclusive position lower bound, so the next request
 * starts after the last served unique position. A short page is the end of the
 * collection. Kept as a pure function so the boundary behaviour (a full page
 * that already crosses position 2,000 still asks for the next bounded page) is
 * covered by a direct test instead of rendering thousands of rows.
 *
 * @param lastPage - The most recently served page of source occurrences.
 * @returns The next position cursor, or undefined when the source is complete.
 */
export function nextCblSourcePageParam(
  lastPage: CBLSourceListDetail,
): number | undefined {
  const last = lastPage.entries.at(-1)
  return last && lastPage.entries.length >= CBL_SOURCE_PAGE_SIZE
    ? last.position + 1
    : undefined
}

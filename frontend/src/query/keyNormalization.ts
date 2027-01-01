/** Normalize a free-text Queue/Completed/Excluded search term for query keys. */
export function normalizedSearch(search?: string): string | null {
  const value = search?.trim()
  return value ? value : null
}

/**
 * Normalize a Queue tag-filter selection for query keys (#8277): unique,
 * ascending ids joined with commas, or `null` when nothing is selected. The
 * canonical form keeps one selection order-independent, so selecting the same
 * tags in a different order reuses the cached Queue pages.
 */
export function normalizedTags(tags?: readonly number[] | null): string | null {
  const ids = [...new Set(tags ?? [])]
    .filter((id) => Number.isInteger(id) && id > 0)
    .sort((a, b) => a - b)
  return ids.length ? ids.join(',') : null
}

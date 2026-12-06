/** Normalize a free-text Queue/Completed/Excluded search term for query keys. */
export function normalizedSearch(search?: string): string | null {
  const value = search?.trim()
  return value ? value : null
}

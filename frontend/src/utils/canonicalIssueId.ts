import { isNumber } from './runtimeChecks'

/**
 * A canonical owned issue identifier is a positive integer. Zero, negative,
 * fractional, `NaN`, `null`, `undefined` and non-numeric values are not owned
 * issues, so they must never mount a shared issue card or drive a read
 * handoff.
 *
 * @param value - Candidate issue id from an API projection or route state.
 * @returns The canonical id, or `null` when the value is not owned.
 */
export function canonicalIssueId(value: unknown): number | null {
  if (!isNumber(value) || !Number.isInteger(value) || value <= 0) return null
  return value
}

/**
 * Keep only canonical issue ids, preserving first-seen order and removing
 * duplicates. Shared-card fetches take the result directly, so one repeated id
 * in a page or edge list cannot trigger a duplicate request.
 *
 * @param values - Candidate issue ids in display order.
 * @returns Canonical, de-duplicated ids.
 */
export function canonicalIssueIds(
  values: Iterable<number | null | undefined>,
): number[] {
  const seen = new Set<number>()
  const ids: number[] = []
  for (const value of values) {
    const id = canonicalIssueId(value)
    if (id === null || seen.has(id)) continue
    seen.add(id)
    ids.push(id)
  }
  return ids
}

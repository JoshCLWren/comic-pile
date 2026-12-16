import type { InheritanceSource } from '../../services/api-tags'

/**
 * Reader-facing label for one inherited-tag source (issues #3431, #3557).
 *
 * The backend polymorphic target type is an internal identifier, so it never
 * reaches the reader: canonical `ReadingList` rows render as a reading list,
 * legacy `ContinuityPlan` rows render as a legacy source, threads and
 * issues get their own human nouns, and any unmapped type falls back to a
 * neutral "Source" label that still carries the display name. The fallback is
 * deliberately independent of the raw type string so a future backend type
 * cannot leak into the reader-facing source chooser.
 *
 * Args:
 *   source: One inheritance source returned by the effective-tags API.
 *
 * Returns:
 *   A human-readable label such as `Reading list: Mignolaverse`.
 */
export function sourceLabel(source: InheritanceSource): string {
  const name = source.display_name.trim() || `#${source.target_id}`
  switch (source.target_type) {
    case 'Thread':
      return `Thread: ${name}`
    case 'ReadingList':
      return `Reading list: ${name}`
    case 'ContinuityPlan':
      // Legacy Plan tags are historical data. They keep a truthful label but
      // never advertise a retired Plan product surface.
      return `Legacy source: ${name}`
    case 'Issue':
      return name.startsWith('#') ? `Issue ${name}` : `Issue #${name}`
    default:
      return `Source: ${name}`
  }
}

/**
 * Human-readable source list for inherited-tag explanations (issue #3426):
 * "The Ultimates", or "The Ultimates and Mignolaverse".
 */
export function formatSourceNames(sources: InheritanceSource[]): string {
  const names = [...new Set(sources.map((source) => source.display_name))]
  if (names.length === 0) return 'inheritance'
  if (names.length === 1) return names[0]
  return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`
}

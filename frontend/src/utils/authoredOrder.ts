/**
 * Authored-order vs publication-numbering helpers (#4657).
 *
 * A reader-authored Reading List order is always authoritative. When that
 * order puts a higher issue number before a lower one, the reader is told what
 * the list does and offered the existing reviewed, reversible order editor.
 * These helpers never reorder anything and never emit raw backend ids in copy.
 */
export interface AuthoredOrderEntry {
  issue_id: number
  issue_number: string
  thread_id: number
  series_name?: string
  position?: number
  provider_issue_number?: string | null
  issue_number_alias?: string | null
}

export interface AuthoredOrderConflict {
  earlier: AuthoredOrderEntry
  later: AuthoredOrderEntry
  earlierNumber: number
  laterNumber: number
  message: string
}

/** Parse a display issue number into a comparable numeric value. */
export function numericIssueNumber(value: string): number | null {
  const match = value.trim().match(/^\d+(?:\.\d+)?/)
  if (!match) return null
  const parsed = Number(match[0])
  return Number.isFinite(parsed) ? parsed : null
}

function publicationNumber(entry: AuthoredOrderEntry): string {
  const provider = entry.provider_issue_number?.trim() ?? ''
  if (numericIssueNumber(provider) !== null) return provider
  const alias = entry.issue_number_alias?.trim() ?? ''
  if (numericIssueNumber(alias) !== null) return alias
  return entry.issue_number
}

/**
 * Find consecutive placements within each series where a higher number
 * precedes a lower one. Provider numbering may refine the comparison but never
 * overrides the authored sequence: the list stays exactly as the reader saved it.
 */
export function findAuthoredOrderConflicts(
  entries: readonly AuthoredOrderEntry[],
): AuthoredOrderConflict[] {
  const conflicts: AuthoredOrderConflict[] = []
  const previousByThread = new Map<number, AuthoredOrderEntry>()
  for (const later of entries) {
    const earlier = previousByThread.get(later.thread_id)
    previousByThread.set(later.thread_id, later)
    if (!earlier) continue
    const earlierLabel = publicationNumber(earlier)
    const laterLabel = publicationNumber(later)
    const earlierNumber = numericIssueNumber(earlierLabel)
    const laterNumber = numericIssueNumber(laterLabel)
    if (earlierNumber == null || laterNumber == null) continue
    if (earlierNumber <= laterNumber) continue
    conflicts.push({
      earlier,
      later,
      earlierNumber,
      laterNumber,
      message: `This list places #${earlierLabel} before #${laterLabel}.`,
    })
  }
  return conflicts
}

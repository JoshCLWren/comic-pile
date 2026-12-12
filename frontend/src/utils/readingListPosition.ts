/**
 * Minimal entry projection used by position and eligibility derivation.
 * Only the fields the derivation reads are required.
 */
export interface PositionEntry {
  issue_id: number
  status: string
  skipped: boolean
}

/** True for an entry that still needs to be read in this list. */
export function isUnreadPositionEntry(entry: PositionEntry): boolean {
  return !entry.skipped && entry.status === 'unread'
}

/** True for an entry whose read status is completed. */
export function isCompletedPositionEntry(entry: PositionEntry): boolean {
  return entry.status === 'read'
}

/**
 * Index of the first unread entry in authored order, or -1 when every
 * non-skipped entry is already read.
 */
export function getFirstUnreadIndex(entries: readonly PositionEntry[]): number {
  return entries.findIndex(isUnreadPositionEntry)
}

/** Issue IDs whose read status is completed. */
export function getCompletedIssueIdSet(entries: readonly PositionEntry[]): Set<number> {
  const completed = new Set<number>()
  for (const entry of entries) {
    if (isCompletedPositionEntry(entry)) completed.add(entry.issue_id)
  }
  return completed
}

/**
 * Requirement IDs for one entry that are not completed yet. Completed
 * requirements are satisfied and are not live waits.
 */
export function getUnmetRequirementIds(
  issueId: number,
  requirements: ReadonlyMap<number, readonly number[]>,
  completed: ReadonlySet<number>,
): number[] {
  const waits = requirements.get(issueId) ?? []
  const unmet: number[] = []
  for (const waitId of waits) {
    if (!completed.has(waitId)) unmet.push(waitId)
  }
  return unmet
}

export interface ReadingListPositionSummary {
  /** Index of the first unread entry in authored order; -1 when there is none. */
  index: number
  /** Total entry count. */
  total: number
  /** The current position entry, or null when everything is read or skipped. */
  entry: PositionEntry | null
  /** Unmet requirement IDs of the current position entry. */
  unmetBlockers: number[]
  /** Indices of entries that are actually eligible: not skipped and no unmet wait. */
  eligibleIndices: number[]
}

/**
 * Derive the Reading List position summary from the authored order, entry
 * read statuses, and the canonical stored requirements.
 *
 * The first unread entry in authored order is the current position. An entry
 * is actually eligible when it is not skipped and every requirement is
 * completed; requirements on completed entries are not live waits.
 */
export function summarizeReadingListPosition(
  entries: readonly PositionEntry[],
  requirements: ReadonlyMap<number, readonly number[]>,
): ReadingListPositionSummary {
  const index = getFirstUnreadIndex(entries)
  const completed = getCompletedIssueIdSet(entries)
  const entry = index >= 0 ? entries[index] ?? null : null
  const unmetBlockers = entry ? getUnmetRequirementIds(entry.issue_id, requirements, completed) : []
  const eligibleIndices: number[] = []
  for (let i = 0; i < entries.length; i++) {
    const candidate = entries[i]
    if (candidate.skipped) continue
    if (getUnmetRequirementIds(candidate.issue_id, requirements, completed).length === 0) {
      eligibleIndices.push(i)
    }
  }
  return { index, total: entries.length, entry, unmetBlockers, eligibleIndices }
}

/**
 * Live (unmet) waits per entry. Completed requirements are filtered out so
 * row wait text only reports real blockers.
 */
export function computeLiveWaits(
  entries: readonly PositionEntry[],
  requirements: ReadonlyMap<number, readonly number[]>,
): Map<number, number[]> {
  const completed = getCompletedIssueIdSet(entries)
  const waits = new Map<number, number[]>()
  for (const entry of entries) {
    waits.set(entry.issue_id, getUnmetRequirementIds(entry.issue_id, requirements, completed))
  }
  return waits
}

/** Whether one entry has no unmet (not yet completed) requirement. */
export function isEntryActuallyEligible(
  entry: PositionEntry,
  requirements: ReadonlyMap<number, readonly number[]>,
  completed: ReadonlySet<number>,
): boolean {
  if (entry.skipped) return false
  return getUnmetRequirementIds(entry.issue_id, requirements, completed).length === 0
}

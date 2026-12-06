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
  message: string
}

/** Parse a display issue number into a numeric value for compatibility checks. */
export function numericIssueNumber(value: string): number | null {
  const match = value.trim().match(/^\d+(?:\.\d+)?/)
  if (!match) return null
  const parsed = Number(match[0])
  return Number.isFinite(parsed) ? parsed : null
}

interface ParsedIssueNumber {
  whole: bigint
  decimal: bigint | null
}

function parseIssueNumber(value: string): ParsedIssueNumber | null {
  const match = value.trim().match(/^(\d+)(?:\.(\d+))?/)
  if (!match) return null
  return {
    whole: BigInt(match[1]),
    decimal: match[2] === undefined ? null : BigInt(match[2]),
  }
}

/** Compare comic issue labels without collapsing decimal suffixes such as 1.10 to 1.1. */
export function compareIssueNumbers(left: string, right: string): number | null {
  const earlier = parseIssueNumber(left)
  const later = parseIssueNumber(right)
  if (!earlier || !later) return null
  if (earlier.whole !== later.whole) return earlier.whole < later.whole ? -1 : 1
  if (earlier.decimal === later.decimal) return 0
  if (earlier.decimal === null) return -1
  if (later.decimal === null) return 1
  return earlier.decimal < later.decimal ? -1 : 1
}

function numericLabel(value: string | null | undefined): string | null {
  const label = value?.trim() ?? ''
  return numericIssueNumber(label) === null ? null : label
}

/**
 * Choose one numbering scale for both entries. Mixing a confirmed provider
 * number with an unmapped authored number would manufacture false conflicts.
 */
function comparableLabels(
  earlier: AuthoredOrderEntry,
  later: AuthoredOrderEntry,
): { earlier: string; later: string } | null {
  const earlierProvider = numericLabel(earlier.provider_issue_number)
  const laterProvider = numericLabel(later.provider_issue_number)
  if (earlierProvider && laterProvider) return { earlier: earlierProvider, later: laterProvider }

  const earlierAlias = numericLabel(earlier.issue_number_alias)
  const laterAlias = numericLabel(later.issue_number_alias)
  if (earlierAlias && laterAlias) return { earlier: earlierAlias, later: laterAlias }

  const earlierAuthored = numericLabel(earlier.issue_number)
  const laterAuthored = numericLabel(later.issue_number)
  if (earlierAuthored && laterAuthored) return { earlier: earlierAuthored, later: laterAuthored }
  return null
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
    const labels = comparableLabels(earlier, later)
    if (!labels) continue
    const ordering = compareIssueNumbers(labels.earlier, labels.later)
    if (ordering == null || ordering <= 0) continue
    conflicts.push({
      earlier,
      later,
      message: `This list places #${labels.earlier} before #${labels.later}.`,
    })
  }
  return conflicts
}

type NumberingScale = (entry: AuthoredOrderEntry) => string | null

/**
 * Scales are tried from the most specific numbering to the authored fallback,
 * matching the order used when reporting conflicts. A run only accepts a scale
 * when the reorder actually clears every conflict in that series.
 */
const NUMBERING_SCALES: readonly NumberingScale[] = [
  (entry) => numericLabel(entry.provider_issue_number),
  (entry) => numericLabel(entry.issue_number_alias),
  (entry) => numericLabel(entry.issue_number),
]

function reorderRun<T extends AuthoredOrderEntry>(
  run: readonly T[],
  scale: NumberingScale,
): T[] | null {
  const slots = run.flatMap((entry, index) => {
    const label = scale(entry)
    return label === null ? [] : [{ entry, index, label }]
  })
  if (slots.length < 2) return null
  const sorted = [...slots].sort(
    (left, right) => compareIssueNumbers(left.label, right.label) ?? 0,
  )
  const next = [...run]
  slots.forEach((slot, slotIndex) => {
    next[slot.index] = sorted[slotIndex].entry
  })
  return next.some((entry, index) => entry !== run[index]) ? next : null
}

/**
 * Compute the smallest local correction for the reported numbering conflicts.
 *
 * Only entries whose numbering is comparable move; non-numeric entries such as
 * `Annual` keep their exact position. Other series never move. The returned
 * array is a proposal for explicit review — this helper never saves, and it
 * returns `null` when the authored order already agrees with numbering.
 */
export function proposeAuthoredOrderCorrection<T extends AuthoredOrderEntry>(
  entries: readonly T[],
): T[] | null {
  const originalConflicts = findAuthoredOrderConflicts(entries).length
  if (originalConflicts === 0) return null
  const indicesByThread = new Map<number, number[]>()
  entries.forEach((entry, index) => {
    const indices = indicesByThread.get(entry.thread_id)
    if (indices) indices.push(index)
    else indicesByThread.set(entry.thread_id, [index])
  })
  const next = [...entries]
  for (const indices of indicesByThread.values()) {
    if (indices.length < 2) continue
    const run = indices.map((index) => entries[index])
    if (findAuthoredOrderConflicts(run).length === 0) continue
    const corrected = NUMBERING_SCALES.map((scale) => reorderRun(run, scale)).find(
      (candidate) => candidate !== null && findAuthoredOrderConflicts(candidate).length === 0,
    )
    if (!corrected) continue
    indices.forEach((index, runIndex) => {
      next[index] = corrected[runIndex]
    })
  }
  if (next.every((entry, index) => entry === entries[index])) return null
  return findAuthoredOrderConflicts(next).length < originalConflicts ? next : null
}

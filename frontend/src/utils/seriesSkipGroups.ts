import type { CustomCBLEntry } from '../services/api-custom-cbl'

export interface SeriesSkipGroup {
  /** Durable series identity; same-named volumes stay separate. */
  threadId: number
  seriesName: string
  /** Reader-facing label, disambiguated when two volumes share a name. */
  label: string
  /** Total entries in this series in the current draft/list. */
  entryCount: number
  skippedCount: number
  readSkippedCount: number
  unreadSkippedCount: number
  /** Every entry in the series is skipped. */
  fullySkipped: boolean
  /** The series' entries in their stored order. */
  entries: CustomCBLEntry[]
}

/**
 * Group a list's entries by publishing series for the skip controls and the
 * skipped-entries manager.
 *
 * Groups appear in first-appearance order. Reader-owned titles can collide
 * because two volumes may share a series name, so colliding names get the
 * same readable `(run 1)`, `(run 2)`, ... suffix the CBL naming convention
 * uses; the visible label and the control name always identify one volume.
 *
 * @param entries - Every entry currently in the draft or list.
 * @returns One group per series, in first-appearance order.
 */
export function groupEntriesBySeries(entries: readonly CustomCBLEntry[]): SeriesSkipGroup[] {
  const groups = new Map<number, CustomCBLEntry[]>()
  for (const entry of entries) {
    const existing = groups.get(entry.thread_id)
    if (existing) existing.push(entry)
    else groups.set(entry.thread_id, [entry])
  }
  const nameCounts = new Map<string, number>()
  for (const seriesEntries of groups.values()) {
    const seriesName = seriesEntries[0]!.series_name
    nameCounts.set(seriesName, (nameCounts.get(seriesName) ?? 0) + 1)
  }
  const runsByName = new Map<string, number>()
  return Array.from(groups.entries()).map(([threadId, seriesEntries]) => {
    const seriesName = seriesEntries[0]!.series_name
    let label = seriesName
    if ((nameCounts.get(seriesName) ?? 0) > 1) {
      const run = (runsByName.get(seriesName) ?? 0) + 1
      runsByName.set(seriesName, run)
      label = `${seriesName} (run ${run})`
    }
    const skipped = seriesEntries.filter((entry) => entry.skipped)
    const readSkippedCount = skipped.filter((entry) => entry.status === 'read').length
    return {
      threadId,
      seriesName,
      label,
      entryCount: seriesEntries.length,
      skippedCount: skipped.length,
      readSkippedCount,
      unreadSkippedCount: skipped.length - readSkippedCount,
      fullySkipped: skipped.length === seriesEntries.length,
      entries: seriesEntries,
    }
  })
}

/** The skipped entries across the whole list, in stored order. */
export function skippedEntries(entries: readonly CustomCBLEntry[]): CustomCBLEntry[] {
  return entries.filter((entry) => entry.skipped)
}

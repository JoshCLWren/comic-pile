import type { ReadingListReader } from '../services/api-custom-cbl'

/** One bounded transit neighborhood; presentation only, never a list edit. */
export const TRANSIT_STOP_WINDOW = 6

export type TransitEntry = ReadingListReader['entries'][number]

export interface TransitStop {
  entry: TransitEntry
  /** Zero-based position of this stop inside the full saved reader list. */
  entryIndex: number
}

export interface TransitTrack {
  /** Stable ComicPile thread id, never a provider id or a title alone. */
  threadId: number
  /** Display label for the publishing series that owns this track. */
  seriesName: string
  stops: TransitStop[]
}

export interface TransitNeighborhood {
  stops: TransitStop[]
  /** Tracks ordered by first appearance in the bounded window. */
  tracks: TransitTrack[]
  /** First zero-based entry index included in the window. */
  startIndex: number
  /** Last zero-based entry index included in the window. */
  endIndex: number
  /** First authored position included in the window. */
  startPosition: number
  /** Last authored position included in the window. */
  endPosition: number
  /** Index of the selected entry in the full reader list. */
  selectedIndex: number
  /** Number of stops actually drawn in this window. */
  windowSize: number
  /**
   * Number of entries in the input sequence. When the caller omits entries
   * from the display (e.g. skipped entries), this is the visible length,
   * never the saved list length.
   */
  total: number
  /**
   * Saved list length including entries omitted from the input sequence.
   * Authored positions index into the saved list, so this is the only
   * coherent denominator for a saved-position range. Defaults to `total`
   * and never drops below it.
   */
  savedTotal: number
  /** True only when the saved list is longer than one bounded window. */
  bounded: boolean
}

/**
 * Pick one bounded window around the selected saved position.
 *
 * Even windows lead with `floor((size - 1) / 2)` entries so the selected stop
 * stays inside the visible range while first and last selections clamp safely.
 * A six-entry window therefore shows two earlier and three later stops, which
 * keeps a strict blocker immediately after the selected unread issue visible.
 */
export function boundedTransitStart(
  total: number,
  selectedIndex: number,
  windowSize = TRANSIT_STOP_WINDOW,
): number {
  if (total <= 0 || windowSize <= 0) return 0
  const size = Math.min(windowSize, total)
  const clampedIndex = Math.min(Math.max(selectedIndex, 0), total - 1)
  const lead = Math.floor((size - 1) / 2)
  return Math.min(Math.max(clampedIndex - lead, 0), total - size)
}

/**
 * Build the single bounded neighborhood rendered by the transit map.
 *
 * The full compact list still renders every saved entry. This helper only
 * decides which nearby stops the map may show and how they group into stable
 * publishing-thread tracks.
 */
export function buildTransitNeighborhood(
  entries: readonly TransitEntry[],
  selectedIssueId: number | null,
  windowSize = TRANSIT_STOP_WINDOW,
  anchorIssueId: number | null = null,
  savedTotal?: number,
): TransitNeighborhood {
  const total = entries.length
  // Window math indexes the input sequence, but saved positions index the
  // saved list; keep both lengths so a range never pairs a saved position
  // with the visible-entry count as its denominator.
  const resolvedSavedTotal = Math.max(total, savedTotal ?? total)
  const rawSelectedIndex = entries.findIndex((entry) => entry.issue_id === selectedIssueId)
  const selectedIndex = rawSelectedIndex >= 0 ? rawSelectedIndex : 0
  const anchor = entries.findIndex((entry) => entry.issue_id === anchorIssueId)
  const startIndex = anchor >= 0 ? anchor : boundedTransitStart(total, selectedIndex, windowSize)
  const endIndex = Math.min(total, startIndex + Math.min(windowSize, total))
  const stops = entries.slice(startIndex, endIndex).map((entry, offset) => ({
    entry,
    entryIndex: startIndex + offset,
  }))

  const tracks: TransitTrack[] = []
  const tracksByThread = new Map<number, TransitTrack>()
  for (const stop of stops) {
    const existing = tracksByThread.get(stop.entry.thread_id)
    if (existing) {
      existing.stops.push(stop)
      continue
    }
    const track: TransitTrack = {
      threadId: stop.entry.thread_id,
      seriesName: stop.entry.series_name,
      stops: [stop],
    }
    tracksByThread.set(track.threadId, track)
    tracks.push(track)
  }

  const first = entries[startIndex]
  const last = entries[Math.max(startIndex, endIndex - 1)]
  return {
    stops,
    tracks,
    startIndex,
    endIndex,
    startPosition: first?.position ?? 0,
    endPosition: last?.position ?? 0,
    selectedIndex,
    windowSize: stops.length,
    total,
    savedTotal: resolvedSavedTotal,
    bounded: total > stops.length,
  }
}

/**
 * Stable hue for one publishing-thread track.
 *
 * A track is colored from its stable ComicPile thread id, so the same series
 * keeps the same color across windows, jumps, reloads and view modes. The hue
 * is always paired with the textual series label and the numbered positions;
 * color is never the only carrier of track identity.
 */
export function transitTrackHue(threadId: number): number {
  // Golden-angle step spreads sequential thread ids across the wheel.
  const hue = (Math.trunc(threadId) * 137) % 360
  return hue < 0 ? hue + 360 : hue
}

export interface TransitWindowOption {
  /** Zero-based index of the first entry in this jump window. */
  startIndex: number
  /** Zero-based index of the last entry in this jump window. */
  endIndex: number
  startPosition: number
  endPosition: number
  /** Exact issue id anchoring this window, independent of selection. */
  issueId: number
}

/**
 * Non-overlapping jump windows covering the whole saved order.
 *
 * The range control offers these so a reader can jump to any part of a long
 * list without changing the selected issue.
 */
export function transitWindowOptions(
  entries: readonly TransitEntry[],
  windowSize = TRANSIT_STOP_WINDOW,
): TransitWindowOption[] {
  const total = entries.length
  if (total === 0) return []
  const size = Math.max(1, Math.min(windowSize, total))
  const options: TransitWindowOption[] = []
  for (let startIndex = 0; startIndex < total; startIndex += size) {
    const endIndex = Math.min(total - 1, startIndex + size - 1)
    options.push({
      startIndex,
      endIndex,
      startPosition: entries[startIndex].position,
      endPosition: entries[endIndex].position,
      issueId: entries[startIndex].issue_id,
    })
  }
  return options
}

/**
 * Exact previous/next saved issue around the selected index, or null at the
 * ends of the list. Stepping never leaves the saved order.
 */
export function transitStepIssueId(
  entries: readonly TransitEntry[],
  selectedIndex: number,
  direction: -1 | 1,
): number | null {
  const target = selectedIndex + direction
  if (target < 0 || target >= entries.length) return null
  return entries[target].issue_id
}

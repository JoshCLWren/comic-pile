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
  /** Full saved list length, never shortened by the preview. */
  total: number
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
): TransitNeighborhood {
  const total = entries.length
  const rawSelectedIndex = entries.findIndex((entry) => entry.issue_id === selectedIssueId)
  const selectedIndex = rawSelectedIndex >= 0 ? rawSelectedIndex : 0
  const startIndex = boundedTransitStart(total, selectedIndex, windowSize)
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
    bounded: total > stops.length,
  }
}

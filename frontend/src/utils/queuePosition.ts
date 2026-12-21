/**
 * One destination computation for the Queue reposition dialog (#7625).
 *
 * The PATCH `/api/v2/queue-entries/{thread_id}` body's `position` is the
 * reader-visible dense ordinal after the move: readable rows first, then
 * blocked rows, each by `queue_position` then id. The slider is a zero-based
 * index over that same order, so the preview and the request must both come
 * from this module:
 *
 * - `targetPosition` is `destinationIndex + 1` (the value sent to the API),
 * - `order` is the list with the moved entry removed and re-inserted at that
 *   same destination index (the order the preview renders).
 *
 * Deriving the current index from the live list, not from a dialog snapshot's
 * `queue_position`, keeps the slider's basis identical to the server's. A
 * snapshot goes stale after a move and a stored position counts blocked rows
 * that the reader-visible order groups differently, and either mismatch turns
 * a one-step move into a two-step one.
 */

/** Minimum shape the queue order needs from a thread. */
export interface QueuePositionEntry {
  id: number
  queue_position: number
  is_blocked?: boolean
}

/** The shared result of one requested reposition. */
export interface QueueMove<T extends QueuePositionEntry> {
  /** Reader-visible order before the move. */
  ordered: T[]
  /** Zero-based index of the moved entry in `ordered`, or -1 when unknown. */
  currentIndex: number
  /** Zero-based clamped destination index. */
  destinationIndex: number
  /** One-based final ordinal submitted to the reposition API. */
  targetPosition: number
  /** Signed distance `currentIndex - destinationIndex`; positive moves up. */
  offset: number
  /** Reader-visible order after the move. */
  order: T[]
}

/**
 * The Queue's reader-visible order: readable rows before blocked rows, then
 * `queue_position`, then id. This mirrors the server's `order_display_rows`
 * comparator so a slider index means the same thing on both sides.
 */
export function compareQueueDisplayOrder(a: QueuePositionEntry, b: QueuePositionEntry): number {
  const blocked = Number(Boolean(a.is_blocked)) - Number(Boolean(b.is_blocked))
  if (blocked !== 0) return blocked
  if (a.queue_position !== b.queue_position) return a.queue_position - b.queue_position
  return a.id - b.id
}

/** Sort a copy of `entries` into the reader-visible Queue order. */
export function queueDisplayOrder<T extends QueuePositionEntry>(entries: readonly T[]): T[] {
  return [...entries].sort(compareQueueDisplayOrder)
}

/**
 * Resolve one reposition request.
 *
 * @param entries - Threads in any order; they are sorted into display order.
 * @param movedId - Thread being repositioned.
 * @param requestedIndex - Zero-based slider index, or null for "no change".
 * @param options.maxIndex - Authoritative last index (`queue size - 1`).
 * @param options.fallbackPosition - Stored position used only when `movedId`
 *   is outside the loaded list.
 */
export function resolveQueueMove<T extends QueuePositionEntry>(
  entries: readonly T[],
  movedId: number,
  requestedIndex: number | null,
  options: { maxIndex?: number; fallbackPosition?: number } = {},
): QueueMove<T> {
  const ordered = queueDisplayOrder(entries)
  const maxIndex = Math.max(0, options.maxIndex ?? ordered.length - 1)
  const liveIndex = ordered.findIndex((entry) => entry.id === movedId)
  const fallbackIndex = (options.fallbackPosition ?? 0) - 1
  const currentIndex = liveIndex >= 0
    ? Math.min(liveIndex, maxIndex)
    : fallbackIndex >= 0 && fallbackIndex <= maxIndex
      ? fallbackIndex
      : -1
  const requested = requestedIndex ?? Math.max(0, currentIndex)

  // The server clamps a readable entry to the readable group and a blocked
  // entry to the blocked group (#4181). Mirror that only when the whole queue
  // is loaded; a partial page cannot know where the first blocked row is.
  const firstBlocked = ordered.findIndex((entry) => entry.is_blocked)
  const movedBlocked = ordered.find((entry) => entry.id === movedId)?.is_blocked
  const fullQueueLoaded = ordered.length > maxIndex
  let groupStart = 0
  let groupEnd = maxIndex
  if (fullQueueLoaded && firstBlocked >= 0 && movedBlocked !== undefined) {
    if (movedBlocked) {
      groupStart = firstBlocked
    } else {
      groupEnd = firstBlocked - 1
    }
  }
  const destinationIndex = Math.min(
    Math.max(Math.trunc(requested), groupStart),
    Math.max(groupStart, groupEnd),
  )

  const order = [...ordered]
  const from = order.findIndex((entry) => entry.id === movedId)
  if (from >= 0) {
    const [moved] = order.splice(from, 1)
    if (moved !== undefined) {
      order.splice(Math.min(destinationIndex, order.length), 0, moved)
    }
  }

  return {
    ordered,
    currentIndex,
    destinationIndex,
    targetPosition: destinationIndex + 1,
    offset: currentIndex < 0 ? 0 : currentIndex - destinationIndex,
    order,
  }
}

import type { LibrarySearchResponse } from '../services/api-library-search'

/**
 * Pure grouping for the bounded editorial shelf (#6691).
 *
 * The shelf is a projection of the owner-scoped results the panel already
 * loaded: it never requests another page, never writes reading state and never
 * guesses a missing publisher or decade. A member needs an owned cover, a
 * verified publisher and a real cover year, so an unknown-date issue stays in
 * ordinary search instead of being assigned a decade it cannot prove.
 */

type SearchItem = LibrarySearchResponse['items'][number]

export const EDITORIAL_SHELF_MIN = 2
export const EDITORIAL_SHELF_MAX = 6

export interface EditorialShelfGroup {
  /** Verified publisher exactly as the server returned it for the first member. */
  publisher: string
  /** Decade start year, e.g. 1980 for the 1980s. */
  decade: number
  /** Shelf members in their original server order, bounded to six covers. */
  items: SearchItem[]
}

/** Decade start for a four-digit cover year; anything else is unknown. */
export function decadeOf(year: number | null | undefined): number | null {
  if (year == null || !Number.isInteger(year) || year < 1000 || year > 9999) return null
  return Math.floor(year / 10) * 10
}

function hasOwnedCover(item: SearchItem): boolean {
  return item.image_url != null && item.image_url.trim() !== ''
}

function verifiedPublisher(item: SearchItem): string | null {
  const publisher = item.publisher?.trim()
  return publisher ? publisher : null
}

/**
 * First qualifying publisher/decade group in result order.
 *
 * Groups are ordered by their first member, so the shelf mirrors the list the
 * reader sees. A group qualifies with at least two distinct covered issues and
 * is bounded to six. Duplicate issue ids never inflate a group.
 */
export function selectEditorialShelf(
  items: readonly SearchItem[],
): EditorialShelfGroup | null {
  const groups = new Map<string, EditorialShelfGroup>()
  const order: string[] = []
  const seen = new Set<string>()

  for (const item of items) {
    if (!hasOwnedCover(item)) continue
    const publisher = verifiedPublisher(item)
    if (publisher == null) continue
    const decade = decadeOf(item.cover_year)
    if (decade == null) continue

    const key = `${publisher.toLocaleLowerCase()}\u0000${decade}`
    let group = groups.get(key)
    if (group == null) {
      group = { publisher, decade, items: [] }
      groups.set(key, group)
      order.push(key)
    }
    const memberKey = `${key}\u0000${item.issue_id}`
    if (seen.has(memberKey)) continue
    seen.add(memberKey)
    group.items.push(item)
  }

  for (const key of order) {
    const group = groups.get(key)
    if (group != null && group.items.length >= EDITORIAL_SHELF_MIN) {
      return { ...group, items: group.items.slice(0, EDITORIAL_SHELF_MAX) }
    }
  }
  return null
}

import { coverUrlForDisplay } from '../utils/coverImageSource'

export interface AmbientCoverReference {
  /** Stable identity for the reference (issue id, uuid, ...). */
  id: string | number
  /**
   * Provider cover URL as stored on the issue. Null or empty references are
   * dropped. The compact provider variant is requested, never the original.
   */
  coverUrl: string | null | undefined
}

/** Hard cap on visible tiles, regardless of container area. */
export const AMBIENT_CANVAS_MAX_TILES = 64
/** Portrait covers: height = width * TILE_ASPECT_RATIO. */
export const AMBIENT_CANVAS_TILE_ASPECT = 3 / 2
/** Tight gutter between tiles. */
export const AMBIENT_CANVAS_TILE_GAP = 6
/** Never shrink a tile below this width; the grid may clip instead. */
export const AMBIENT_CANVAS_MIN_TILE_WIDTH = 72

export interface AmbientGridPlan {
  columns: number
  rows: number
  tileWidth: number
  tileHeight: number
  gap: number
  /** Vertical offset that centers the (taller-than-canvas) grid; tiles bleed off both edges. */
  offsetY: number
  tileCount: number
}

/**
 * Plan a tightly spaced portrait-tile grid covering a width x height canvas.
 *
 * Tiles keep the 2:3 cover aspect ratio. The grid is exactly `width` wide,
 * tall enough to overflow the canvas symmetrically, and clipped by the
 * caller's `overflow: hidden`. The chosen column count is the largest that
 * keeps the tile count at or below {@link AMBIENT_CANVAS_MAX_TILES}, so small
 * canvases stay sparse and large canvases stay denser without ever exceeding
 * the cap. Returns null when the size is not a positive finite area.
 */
export function planAmbientGrid(width: number, height: number): AmbientGridPlan | null {
  return fitGrid(width, height, AMBIENT_CANVAS_MAX_TILES)
}

function fitGrid(width: number, height: number, limit: number): AmbientGridPlan | null {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    return null
  }
  const gap = AMBIENT_CANVAS_TILE_GAP
  const maxColumns = Math.max(1, Math.floor((width + gap) / (AMBIENT_CANVAS_MIN_TILE_WIDTH + gap)))
  let best: AmbientGridPlan | null = null
  for (let columns = 1; columns <= Math.min(limit, maxColumns); columns += 1) {
    // Fit the columns exactly across the canvas width so no horizontal
    // overflow escapes the frame; the vertical axis bleeds instead.
    const tileWidth = (width + gap) / columns - gap
    const tileHeight = tileWidth * AMBIENT_CANVAS_TILE_ASPECT
    const rows = Math.max(1, Math.ceil((height + gap) / (tileHeight + gap)))
    const tileCount = columns * rows
    if (tileCount > limit) continue
    best = {
      columns,
      rows,
      tileWidth,
      tileHeight,
      gap,
      offsetY: -(rows * tileHeight + (rows - 1) * gap - height) / 2,
      tileCount,
    }
  }
  if (!best) {
    // Degenerate aspect ratio (taller than the budget of portrait tiles in one column):
    // clamp to the tile cap instead of dropping the cover entirely.
    const rows = limit
    const tileHeight = (height + gap) / rows - gap
    const tileWidth = tileHeight / AMBIENT_CANVAS_TILE_ASPECT
    best = { columns: 1, rows, tileWidth, tileHeight, gap, offsetY: 0, tileCount: rows }
  }
  return best
}

export interface ResolvedCover {
  id: string | number
  src: string
}

/**
 * Resolve references to distinct compact-variant URLs, preserving order.
 * Identical provider URLs collapse to one reference so the wall never shows
 * the same artwork twice while distinct covers remain unused.
 */
export function resolveCovers(covers: readonly AmbientCoverReference[]): ResolvedCover[] {
  const seen = new Set<string>()
  const resolved: ResolvedCover[] = []
  for (const reference of covers) {
    if (!reference) continue
    const src = reference.coverUrl ? coverUrlForDisplay(reference.coverUrl, 'compact') : null
    if (!src || seen.has(src)) continue
    seen.add(src)
    resolved.push({ id: reference.id, src })
  }
  return resolved
}

type CreatorExhibitPlan =
  | { state: 'unavailable' }
  | { state: 'ready'; grid: AmbientGridPlan; tiles: ResolvedCover[] }

/** One creator's already reader-scoped, rated artwork. Never mix in filler. */
export function planCreatorExhibit(
  width: number,
  height: number,
  covers: readonly AmbientCoverReference[],
): CreatorExhibitPlan {
  const art = resolveCovers(covers)
  if (art.length < 6) return { state: 'unavailable' }

  // Prefer at most two passes through a small collection. Expand that soft
  // budget only when a very narrow frame needs more rows to fit a full tile.
  const gap = AMBIENT_CANVAS_TILE_GAP
  const rowsAtFullWidth = Math.ceil((height + gap) / (width * AMBIENT_CANVAS_TILE_ASPECT + gap))
  const limit = Math.min(AMBIENT_CANVAS_MAX_TILES, Math.max(art.length * 2, rowsAtFullWidth))
  const grid = fitGrid(width, height, limit)
  if (!grid) return { state: 'unavailable' }

  // Cycle in input order. Only shift when each row contains whole cycles:
  // this breaks vertical matches without skipping art or biasing counts.
  const shiftRows = grid.columns % art.length === 0
  const tiles = Array.from({ length: grid.tileCount }, (_, index) => {
    const shift = shiftRows ? Math.floor(index / grid.columns) : 0
    return art[(index + shift) % art.length]
  })
  return { state: 'ready', grid, tiles }
}

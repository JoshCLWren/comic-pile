/** Estimated height of one collapsed wide Queue row in pixels (#7827). */
export const CARD_HEIGHT = 64

/** Vertical gap between single-column rows; they are separated by a border. */
export const ROW_GAP = 0

/**
 * Total height of one virtual row: card height + vertical gap.
 * Used for `estimateSize` in the virtualizer and must be kept in sync
 * with `CARD_HEIGHT` and `ROW_GAP`.
 */
export const ROW_HEIGHT_WITH_GAP = CARD_HEIGHT + ROW_GAP

/**
 * Pixel buffer for overscan — prevents blank flash during fast scroll.
 * Derived from ~5 rows at the default row height.
 */
export const OVERSCAN_PX = 800

/**
 * Estimated height of one row in the cover-first gallery, including the
 * vertical gap. The virtualizer measures the real row after it renders, so
 * this only needs to be close enough to avoid a large initial scroll jump.
 * A cover tile is a 2/3-aspect image plus compact metadata and actions.
 */
export const GALLERY_ROW_HEIGHT_WITH_GAP = 440

/**
 * Vertical distance (in px) from the top or bottom edge of the scroll
 * container within which a drag-over triggers auto-scrolling for
 * drag-to-reorder in the virtualized list.  Matches ~half a card height.
 */
export const EDGE_SCROLL_ZONE = 80

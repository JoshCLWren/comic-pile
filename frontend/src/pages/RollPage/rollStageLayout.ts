/**
 * Pure geometry for the Roll hero stage (issue #6045).
 *
 * The comic-faced die is the single Roll centerpiece. These helpers describe
 * presentation only: they size the *real projected solid* inside the measured
 * stage and frame the renderer camera so every production denomination reads as
 * a large object. The authoritative pool, face mapping and roll result never
 * pass through this module.
 */

/** Dice sizes the production Roll engine supports. Do not add prototype sizes. */
export const PRODUCTION_DICE_SIDES = [2, 4, 6, 8, 10, 12, 20] as const

export type ProductionDie = (typeof PRODUCTION_DICE_SIDES)[number]

/**
 * Container inset kept around the projected die. It absorbs the rotation
 * envelope (corners swinging past the face-on silhouette) and keeps the
 * button's focus ring clear of the stage edges.
 */
export const HERO_STAGE_INSET = 12

/** Vertical space reserved for the compact candidate control and stage gap. */
export const HERO_STAGE_CHROME = 48

/** Bounds that keep the hero usable on tiny scrollable/zoomed viewports. */
export const HERO_DIE_MIN_SIZE = 160
export const HERO_DIE_MAX_SIZE = 900

export function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value))
}

/**
 * Coerce any caller-supplied die value to a supported production size. An
 * unknown size falls back to d6, matching the scoped die-state fallback.
 */
export function resolveProductionDie(value: number): ProductionDie {
  // SAFETY: PRODUCTION_DICE_SIDES is a literal tuple of ProductionDie members,
  // so a matching `find` returns that exact literal and never an arbitrary
  // number; the nullish fallback is the supported d6.
  return PRODUCTION_DICE_SIDES.find((side) => side === value) ?? 6
}

/**
 * Creator showcase wall geometry (issue #6515).
 *
 * The idle desktop Roll stage shows two tight 2×2 cover banks beside the die.
 * These constants describe presentation only; the wall is mounted only when
 * the measured stage leaves enough spare space beyond the die for both banks,
 * so a narrow window never reserves blank tracks or hides the die.
 */
const SHOWCASE_TILE_WIDTH = 84
const SHOWCASE_TILE_GAP = 6
/** One 2×2 bank: two tiles plus the tight inner gap. */
export const SHOWCASE_BANK_WIDTH = SHOWCASE_TILE_WIDTH * 2 + SHOWCASE_TILE_GAP
/** Clear breathing room between a bank and the die. */
const SHOWCASE_SIDE_CLEARANCE = 24
/** Both banks plus their clearance must fit beside the die. */
const SHOWCASE_MIN_SPARE_WIDTH = (SHOWCASE_BANK_WIDTH + SHOWCASE_SIDE_CLEARANCE) * 2
/** Minimum stage height for two stacked covers, meta and controls. */
const SHOWCASE_MIN_HEIGHT = 380

/**
 * Whether the measured Roll stage has enough spare space for the idle wall.
 * Width is judged against the rendered die size; height keeps the bank, meta
 * and controls from crowding the caption or candidate control.
 */
export function hasShowcaseSpace(width: number, height: number, dieSize: number): boolean {
  if (!Number.isFinite(width) || !Number.isFinite(height) || !Number.isFinite(dieSize)) return false
  return width - dieSize >= SHOWCASE_MIN_SPARE_WIDTH && height >= SHOWCASE_MIN_HEIGHT
}

/**
 * Camera framing for the hero renderer. The shared Dice3D camera defaults to
 * `z = 4`, which leaves a comic face occupying roughly half of its canvas —
 * the prototype's "too small" die. Each solid has a different bounding radius,
 * so a small per-denomination table keeps the projected silhouette close to
 * 75–90% of the measured stage without clipping it while spinning.
 *
 * Values are presentation-only and intentionally conservative: the rotation
 * envelope, not a single face-on frame, must stay inside the stage.
 */
const HERO_CAMERA_DISTANCE: Record<ProductionDie, number> = {
  2: 2.55,
  4: 2.55,
  6: 3.99,
  8: 2.55,
  10: 2.7,
  12: 2.8,
  20: 2.65,
}

export function resolveHeroCameraDistance(value: number): number {
  return HERO_CAMERA_DISTANCE[resolveProductionDie(value)]
}

/**
 * Size the square hero button from the *measured* stage, not from a guessed
 * breakpoint. Width and height both constrain it: a short landscape window and
 * a narrow phone both get a die that fills their limiting dimension. A zero or
 * unmeasured stage yields the minimum rather than a negative canvas size.
 */
export function computeHeroDieSize(width: number, height: number): number {
  const usableWidth = (Number.isFinite(width) ? width : 0) - HERO_STAGE_INSET * 2
  const usableHeight =
    (Number.isFinite(height) ? height : 0) - HERO_STAGE_INSET * 2 - HERO_STAGE_CHROME
  return clamp(Math.floor(Math.min(usableWidth, usableHeight)), HERO_DIE_MIN_SIZE, HERO_DIE_MAX_SIZE)
}

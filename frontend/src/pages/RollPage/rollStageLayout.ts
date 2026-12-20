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
 * Ambient wall geometry (issue #6870, replacing the #6515 banks).
 *
 * The idle Roll stage paints one shared connected cover canvas behind the
 * die, so the wall needs no spare width beside the die: it fills whatever
 * stage was measured. The minima below only keep a squeezed or unmeasured
 * stage (a tiny zoomed window, a zero-size jsdom box) from mounting a wall
 * whose tiles and foreground band would crowd the die. Presentation only;
 * the authoritative pool and die geometry never pass through here.
 */
const SHOWCASE_MIN_STAGE_WIDTH = 300
const SHOWCASE_MIN_STAGE_HEIGHT = 300

/**
 * Whether the measured Roll stage is large enough for the idle ambient wall.
 */
export function hasAmbientWallSpace(width: number, height: number): boolean {
  if (!Number.isFinite(width) || !Number.isFinite(height)) return false
  return width >= SHOWCASE_MIN_STAGE_WIDTH && height >= SHOWCASE_MIN_STAGE_HEIGHT
}

/**
 * Camera framing for the hero renderer. The shared Dice3D camera defaults to
 * `z = 4`, which leaves a comic face occupying roughly half of its canvas —
 * the prototype's "too small" die. Each solid has a different bounding radius,
 * so a small per-denomination table keeps the projected silhouette close to
 * 75–90% of the measured stage without clipping it while spinning.
 *
 * Values are presentation-only and intentionally conservative: the rotation
 * envelope, not a single face-on frame, must stay inside the stage. The d2
 * coin flips about one axis and its envelope barely varies, so it needs the
 * most headroom; the d4 tetrahedron sits at the 0.90 line and gets a little
 * more. The d6 stays just under the shared 4-unit default bound asserted by
 * rollStageLayout.test.ts.
 */
const HERO_CAMERA_DISTANCE: Record<ProductionDie, number> = {
  2: 2.65,
  4: 2.6,
  6: 3.99,
  8: 2.55,
  10: 2.7,
  12: 2.8,
  20: 2.72,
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

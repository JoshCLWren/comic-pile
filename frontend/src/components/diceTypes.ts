import type { DiceSpecialFace } from './diceSpecialFaces'
import { isFunction, isNumber, isObject } from '../utils/runtimeChecks'

export type DiceSide = 2 | 4 | 6 | 8 | 10 | 12 | 20 | 30 | 50 | 100

export function isDiceSide(value: number): value is DiceSide {
  return value === 2 || value === 4 || value === 6 || value === 8 || value === 10 || value === 12 || value === 20 || value === 30 || value === 50 || value === 100
}

export interface DiceRenderGlobalConfig {
  tileSize: number
  uvInset: number
  fontScale: number
  textOffsetX: number
  textOffsetY: number
  borderWidth: number
  triangleUvRadius: number
  d12UvRadius: number
  d10UvPadding: number
  d10AutoCenter: boolean
  d10TopOffsetX: number
  d10TopOffsetY: number
  d10BottomOffsetX: number
  d10BottomOffsetY: number
  textColor: string
  borderColor: string
  backgroundColor: string
  edgeColor: string
  fontFamily: string
  fontWeight: string
}

export type DiceRenderSideConfig = Partial<DiceRenderGlobalConfig>

export interface DiceRenderConfig {
  global: DiceRenderGlobalConfig
  perSides: Partial<Record<number, DiceRenderSideConfig>>
}

/** One authoritative pool face. `issueId` may be 0 and must never be truthiness-checked. */
export interface DiceFaceArt {
  face: number
  issueId: number | null
  threadId?: number | null
  coverUrl: string | null
  identityLabel?: string
  /**
   * A typed special action occupying this face instead of a comic (#6792).
   * Ranked actions may carry the exact comic target already resolved by the
   * caller; the renderer never chooses one itself.
   */
  action?: DiceSpecialFace | null
}

/**
 * One authoritative spin command. A new `token` starts exactly one spin; the
 * renderer reports the same token back when the commanded face is settled.
 */
export interface DiceSpinCommand {
  token: number
  face: number
  issueId?: number | null
  threadId?: number | null
  identityLabel?: string | null
}

/**
 * Browser-owned launch context for one accepted Roll activation (#7234).
 * The normalized pointer position and fresh entropy shape the local throw
 * trajectory only: it is never sent to the API and never influences the
 * authoritative winner.
 */
export interface DiceRollLaunch {
  /** Normalized local pointer position at activation, clamped to [0, 1]. */
  pointerX: number
  pointerY: number
  /** Fresh per-activation entropy, so a repeat click still varies the path. */
  seed: number
}

/** Neutral pointer position for keyboard and assistive activation (#7234). */
export const NEUTRAL_ROLL_POINTER = 0.5

function clampUnit(value: number): number {
  return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : NEUTRAL_ROLL_POINTER
}

function freshEntropy(): number {
  const webCrypto = globalThis.crypto
  if (webCrypto != null && isFunction(webCrypto.getRandomValues)) {
    const buffer = new Uint32Array(1)
    webCrypto.getRandomValues(buffer)
    return buffer[0] >>> 0
  }
  return Math.floor(Math.random() * 0x100000000) >>> 0
}

/**
 * Deterministic seed mix for one activation: the normalized pointer position
 * contributes trajectory shape and the entropy contributes freshness, so the
 * same coordinates on a repeat activation still produce a different seed.
 */
export function mixRollLaunchSeed(pointerX: number, pointerY: number, entropy: number): number {
  let hash = 2166136261
  const mix = (value: number) => {
    hash = Math.imul(hash ^ (value >>> 0), 16777619) >>> 0
  }
  mix(Math.round(clampUnit(pointerX) * 0xffff))
  mix(Math.round(clampUnit(pointerY) * 0xffff))
  mix(entropy >>> 0)
  return hash
}

/** Build the launch context for one activation at a normalized position. */
export function createRollLaunch(
  pointerX: number = NEUTRAL_ROLL_POINTER,
  pointerY: number = NEUTRAL_ROLL_POINTER,
): DiceRollLaunch {
  const x = clampUnit(pointerX)
  const y = clampUnit(pointerY)
  return { pointerX: x, pointerY: y, seed: mixRollLaunchSeed(x, y, freshEntropy()) }
}

/**
 * Runtime shape guard: callers may hand a stray event object to `handleRoll`.
 * Decoded with the shared runtime-check helpers instead of `typeof` narrowing.
 */
export function isDiceRollLaunch(value: unknown): value is DiceRollLaunch {
  if (!isObject(value)) return false
  return isNumber(value.pointerX) && isNumber(value.pointerY) && isNumber(value.seed)
}

export interface Dice3DProps {
  sides?: DiceSide
  value?: number
  isRolling?: boolean
  freeze?: boolean
  lockMotion?: boolean
  color?: number
  onRollComplete?: (() => void) | null
  renderConfig?: Partial<DiceRenderConfig> | null
  showValue?: boolean
  /** Optional exact-issue artwork. Omit for the legacy numeral renderer. */
  faceArt?: readonly DiceFaceArt[] | null
  /**
   * Presentation-only camera framing. The shared default (4) keeps every
   * existing caller's framing unchanged; the Roll hero passes a closer camera
   * so the projected solid fills its measured stage (issue #6045).
   */
  cameraDistance?: number
  /** Authoritative spin-to-face command from the Roll offer response (#6046). */
  spin?: DiceSpinCommand | null
  /** Fired once per spin token when the exact face is front-facing and upright. */
  onSettled?: ((token: number, face: number) => void) | null
  /** Reduced motion skips idle motion and settles without a decorative spin. */
  reducedMotion?: boolean
  /** Pause idle motion while a candidate/inspection surface owns attention. */
  idlePaused?: boolean
  /**
   * Browser-owned launch context for the current activation (#7234). Shapes
   * the continuous throw's trajectory only; never sent to the API.
   */
  launch?: DiceRollLaunch | null
  /** Presentation-only comic showcase; reports the face most directly facing the reader. */
  onPreviewFace?: ((face: number | null) => void) | null
}

import type { DiceSpecialFace } from './diceSpecialFaces'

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
 * Presentation-only launch context captured once per accepted activation
 * (#7234). `x`/`y` are normalized local activation coordinates in [-1, 1]
 * (0,0 for keyboard/assistive activation) and `seed` mixes them with fresh
 * entropy. Nothing here is sent to the API.
 */
export interface DiceLaunchContext {
  x: number
  y: number
  seed: number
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
  /** Stable launch context for the draw whose landing sequence owns this step. */
  launch?: DiceLaunchContext | null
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
  /** Stable seeded launch context for the in-flight draw (#7234). */
  launch?: DiceLaunchContext | null
  /** Fired once per spin token when the exact face is front-facing and upright. */
  onSettled?: ((token: number, face: number) => void) | null
  /** Reduced motion skips idle motion and settles without a decorative spin. */
  reducedMotion?: boolean
  /** Pause idle motion while a candidate/inspection surface owns attention. */
  idlePaused?: boolean
  /** Live mouse position on the idle die; absent on touch and other renderers. */
  idlePointer?: { readonly current: { x: number; y: number } | null }
  /** Presentation-only comic showcase; reports the face most directly facing the reader. */
  onPreviewFace?: ((face: number | null) => void) | null
}

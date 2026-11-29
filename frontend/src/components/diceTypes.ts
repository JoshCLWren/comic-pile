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
}

/**
 * Typed special Roll faces (#6792, part of #4405).
 *
 * A physical face is either a comic or one of three actions. Roll Again draws
 * again on the same frozen plan; Deep Cut and Finish Him! resolve to an exact
 * comic that is already represented on the die. The renderer only presents
 * these descriptors: it never picks a target, changes eligibility, or draws
 * another comic.
 *
 * The symbol geometry is shared by the WebGL atlas painter and the DOM
 * fallback/playground so both surfaces show the same minimalist mark.
 */

export type DiceSpecialFaceKind = 'roll-again' | 'deep-cut' | 'finish-him'

/** An exact comic already on the die that a ranked action resolves to. */
export interface DiceActionTarget {
  issueId: number
  threadId?: number | null
  /** Reader-facing comic identity, already resolved by the caller. */
  identityLabel?: string | null
  /** Short reader-facing reason such as "oldest last read". */
  reason?: string | null
}

/** One typed special face. Ranked actions may carry an already-resolved target. */
export type DiceSpecialFace =
  | { kind: 'roll-again' }
  | { kind: 'deep-cut'; target?: DiceActionTarget | null }
  | { kind: 'finish-him'; target?: DiceActionTarget | null }

export const DICE_SPECIAL_FACE_KINDS: readonly DiceSpecialFaceKind[] = [
  'roll-again',
  'deep-cut',
  'finish-him',
]

const SPECIAL_FACE_LABELS: Record<DiceSpecialFaceKind, string> = {
  'roll-again': 'Roll Again',
  'deep-cut': 'Deep Cut',
  'finish-him': 'Finish Him!',
}

export function isDiceSpecialFaceKind(value: unknown): value is DiceSpecialFaceKind {
  return value === 'roll-again' || value === 'deep-cut' || value === 'finish-him'
}

function normalizeTarget(value: unknown): DiceActionTarget | null {
  if (!value || typeof value !== 'object') return null
  const record = value as Record<string, unknown>
  if (typeof record.issueId !== 'number' || !Number.isInteger(record.issueId) || record.issueId < 0) {
    return null
  }
  const target: DiceActionTarget = { issueId: record.issueId }
  if (typeof record.threadId === 'number' && Number.isInteger(record.threadId)) {
    target.threadId = record.threadId
  }
  if (typeof record.identityLabel === 'string' && record.identityLabel.length > 0) {
    target.identityLabel = record.identityLabel
  }
  if (typeof record.reason === 'string' && record.reason.length > 0) {
    target.reason = record.reason
  }
  return target
}

/** Accept only a well-formed typed action; malformed data falls back to ordinary face states. */
export function normalizeDiceSpecialFace(value: unknown): DiceSpecialFace | null {
  if (!value || typeof value !== 'object') return null
  const record = value as Record<string, unknown>
  if (!isDiceSpecialFaceKind(record.kind)) return null
  if (record.kind === 'roll-again') return { kind: 'roll-again' }
  const target = normalizeTarget(record.target)
  return target ? { kind: record.kind, target } : { kind: record.kind }
}

export function diceSpecialFaceLabel(face: DiceSpecialFace | DiceSpecialFaceKind): string {
  return SPECIAL_FACE_LABELS[typeof face === 'string' ? face : face.kind]
}

/** Target identity for the lower third, or null for Roll Again / an unresolved target. */
export function diceSpecialFaceTargetLabel(face: DiceSpecialFace): string | null {
  if (face.kind === 'roll-again' || !face.target) return null
  return face.target.identityLabel ?? `Issue #${face.target.issueId}`
}

/** Complete accessible name for one action face. */
export function diceSpecialFaceAriaLabel(face: DiceSpecialFace): string {
  const label = diceSpecialFaceLabel(face)
  if (face.kind === 'roll-again') return `${label}: roll this die again`
  const target = diceSpecialFaceTargetLabel(face)
  const reason = face.target?.reason
  const detail = [target, reason].filter(Boolean).join(', ')
  return detail ? `${label}: ${detail}` : `${label}: resolve to a comic already on this die`
}

export type DiceSymbolPoint = readonly [number, number]

export interface DiceSymbolPath {
  points: readonly DiceSymbolPoint[]
  closed?: boolean
}

function arcPoints(
  centerX: number,
  centerY: number,
  radius: number,
  start: number,
  end: number,
  steps: number,
): DiceSymbolPoint[] {
  return Array.from({ length: steps + 1 }, (_, index) => {
    const angle = start + ((end - start) * index) / steps
    return [centerX + radius * Math.cos(angle), centerY + radius * Math.sin(angle)] as const
  })
}

function rollAgainSymbol(): DiceSymbolPath[] {
  const center = 0.5
  const radius = 0.3
  const endAngle = Math.PI * 1.15
  const arc = arcPoints(center, center, radius, -Math.PI * 0.2, endAngle, 28)
  const tip = arc[arc.length - 1]
  const tangent: DiceSymbolPoint = [-Math.sin(endAngle), Math.cos(endAngle)]
  const radial: DiceSymbolPoint = [Math.cos(endAngle), Math.sin(endAngle)]
  const wing = 0.12
  const wingA: DiceSymbolPoint = [
    tip[0] - tangent[0] * wing + radial[0] * wing * 0.75,
    tip[1] - tangent[1] * wing + radial[1] * wing * 0.75,
  ]
  const wingB: DiceSymbolPoint = [
    tip[0] - tangent[0] * wing - radial[0] * wing * 0.75,
    tip[1] - tangent[1] * wing - radial[1] * wing * 0.75,
  ]
  return [{ points: arc }, { points: [wingA, tip, wingB] }]
}

function deepCutSymbol(): DiceSymbolPath[] {
  return [
    { points: [[0.24, 0.18], [0.76, 0.18]] },
    { points: [[0.24, 0.82], [0.76, 0.82]] },
    { points: [[0.3, 0.18], [0.7, 0.5], [0.3, 0.82]] },
    { points: [[0.7, 0.18], [0.3, 0.5], [0.7, 0.82]] },
  ]
}

function finishHimSymbol(): DiceSymbolPath[] {
  return [
    { points: [[0.3, 0.18], [0.3, 0.84]] },
    { points: [[0.3, 0.2], [0.76, 0.2], [0.76, 0.5], [0.3, 0.5]], closed: true },
    { points: [[0.53, 0.2], [0.53, 0.5]] },
    { points: [[0.3, 0.35], [0.76, 0.35]] },
  ]
}

/** Normalized 0..1 stroke paths for one action mark. */
export function getDiceSpecialFaceSymbol(kind: DiceSpecialFaceKind): DiceSymbolPath[] {
  switch (kind) {
    case 'roll-again':
      return rollAgainSymbol()
    case 'deep-cut':
      return deepCutSymbol()
    case 'finish-him':
      return finishHimSymbol()
  }
}

export interface DiceSymbolBox {
  x: number
  y: number
  size: number
}

/**
 * Paint one action mark into an atlas tile (or any square box). Coordinates are
 * absolute so a face's symbol stays rigidly registered to that face's UV tile.
 */
export function drawDiceSpecialFaceSymbol(
  ctx: CanvasRenderingContext2D,
  kind: DiceSpecialFaceKind,
  box: DiceSymbolBox,
  color: string,
): void {
  ctx.strokeStyle = color
  ctx.lineWidth = Math.max(1, box.size * 0.055)
  ctx.lineCap = 'round'
  ctx.lineJoin = 'round'
  for (const path of getDiceSpecialFaceSymbol(kind)) {
    ctx.beginPath()
    path.points.forEach(([normalizedX, normalizedY], index) => {
      const x = box.x + normalizedX * box.size
      const y = box.y + normalizedY * box.size
      if (index === 0) ctx.moveTo(x, y)
      else ctx.lineTo(x, y)
    })
    if (path.closed) ctx.closePath()
    ctx.stroke()
  }
}

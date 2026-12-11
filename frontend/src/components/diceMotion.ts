import type { DiceFaceArt, DiceSpinCommand } from './diceTypes'
import { isFunction, isWindowDefined } from '../utils/runtimeChecks'
import { getFaceRotation, type FaceRotation } from './diceProjection'
import { getArtFaceRotation, type FaceFrame } from './diceArtProjection'

export type DiceMotionPhase = 'idle' | 'tumble' | 'spin' | 'target' | 'settled'

export interface ActiveSpin {
  token: number
  face: number
  startedAt: number | null
  from: FaceRotation
  identity: Pick<DiceSpinCommand, 'issueId' | 'threadId' | 'identityLabel'>
}

/**
 * B3 motion budget. Timestamps come from the renderer's own clock, never from
 * a selection timer: the authoritative offer is already committed when a spin
 * begins. The envelope is short enough to stay responsive, but long enough to
 * show acceleration, actual comic faces and a natural deceleration.
 */
export const SPIN_DURATION_MS = 1080
export const IDLE_Y_RADIANS_PER_MS = 0.00016
export const IDLE_X_RADIANS_PER_MS = 0.00006

export function easeInOutCubic(t: number): number {
  return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2
}

const TURN = 2 * Math.PI
function forward(delta: number): number {
  return ((delta % TURN) + TURN) % TURN
}

function shortest(delta: number): number {
  return forward(delta + Math.PI) - Math.PI
}

/** Unwrap once in the tumble direction rather than reversing at mid-spin. */
export function spinTravel(from: FaceRotation, target: FaceRotation, sides: number): FaceRotation {
  const dx = target.x - from.x
  const dy = target.y - from.y
  const z = shortest(target.z - from.z)
  if (sides === 2) {
    // A coin flips end over end. Only add a turn for a near-identical landing.
    const flip = forward(dx)
    return { x: flip < Math.PI / 2 ? flip + TURN : flip, y: shortest(dy), z }
  }
  return { x: shortest(dx), y: TURN + forward(dy), z }
}

export function prefersReducedMotionFallback(): boolean {
  return (
    isWindowDefined() &&
    isFunction(window.matchMedia) &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  )
}

/** Target rotation for a face, with d2's binary coin landing kept explicit. */
export function getSettledFaceRotation(
  face: number,
  sides: number,
  normals: Parameters<typeof getFaceRotation>[1],
  frames?: ReadonlyMap<number, FaceFrame>,
): FaceRotation {
  if (sides === 2) return { x: face === 2 ? Math.PI : 0, y: 0, z: 0 }
  const frame = sides <= 20 ? frames?.get(face) : undefined
  return frame ? getArtFaceRotation(frame) : getFaceRotation(face, normals)
}

/**
 * Content identity for the comic face projections. Callers legitimately build
 * a fresh array on every render; the GPU atlas must be rebuilt only when an
 * issue/thread/cover tuple actually changes, not when the array reference does.
 */
export function serializeDiceFaceArt(faceArt: readonly DiceFaceArt[] | null | undefined): string {
  if (faceArt == null) return 'none'
  return JSON.stringify(faceArt.map((entry) => [
    entry.face,
    entry.issueId,
    entry.threadId ?? null,
    entry.coverUrl,
    entry.identityLabel ?? null,
  ]))
}

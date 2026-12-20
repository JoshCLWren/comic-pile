import { clampHeroCameraDistance } from './diceGeometryPrimitives'
import type { DiceLaunchContext } from './diceTypes'
import { SPIN_DURATION_MS } from './diceMotion'
import { resolveThrowSeed, type RotationVector } from './diceThrowMotion'
import { pendingMotionClock, pendingReturnWeight } from './diceThrowPending'

/**
 * Seeded spatial throw motion (#7364). Offsets are relative to the die's
 * resting position; the mesh adds them to its own home. The same launch clock
 * and seed shape rotation and translation together, and the authoritative
 * winner still comes only from the Roll offer response.
 */
export interface ThrowSpatialBounds {
  x: number
  y: number
  zNear: number
  zFar: number
}

export interface ThrowSpatialPlan {
  duration: number
  start: RotationVector
  initialDelta: RotationVector
  initialAcceleration: RotationVector
  waves: RotationVector
  bounce: number
  bounds: ThrowSpatialBounds
}

const ZERO_VECTOR: RotationVector = { x: 0, y: 0, z: 0 }
const FOV_DEGREES = 50
const VIEW_FIT = 0.98
export const THROW_CONTACT_PROGRESS = 0.42
export const THROW_REBOUND_PROGRESS = 0.7

/** Front-load the spin without moving its start, finish, or handoff velocity. */
export function impactAngularTime(elapsed: number, duration: number): number {
  const t = Math.max(0, Math.min(1, elapsed / duration))
  return duration * (t + 0.7 * t ** 3 * (1 - t))
}

function seedUnit(seed: number, salt: number): number {
  const x = Math.sin(seed * 127.1 + salt * 311.7) * 43758.5453123
  return x - Math.floor(x)
}

function vary(seed: number, salt: number, min: number, max: number): number {
  return min + (max - min) * seedUnit(seed, salt)
}

function signedVary(seed: number, salt: number, min: number, max: number): number {
  const magnitude = vary(seed, salt, min, max)
  return seedUnit(seed, salt + 1) < 0.5 ? -magnitude : magnitude
}

/**
 * Depth phase for the anchored tumble swing (#7364). The swing is
 * `sin(omega*t + phase) - sin(phase)`, which collapses toward a planar throw
 * when `sin(phase)` pins the sine near an extreme: one lobe vanishes and the
 * die stops dollying toward or away from the camera. Mapping the seeded phase
 * onto three bands where `|sin(phase)| <= 0.5` keeps a meaningful lobe in
 * both depth directions for every seed, with fresh variation between throws.
 */
function depthPhaseFor(seed: number): number {
  const position = seedUnit(seed, 117) * ((2 * Math.PI) / 3)
  const sixth = Math.PI / 6
  const third = Math.PI / 3
  if (position < sixth) return position
  if (position < sixth + third) return (5 * Math.PI) / 6 + (position - sixth)
  return (11 * Math.PI) / 6 + (position - sixth - third)
}

/**
 * Stage bounds from the real die radius and hero camera. The die's projected
 * radius plus the center offset must stay inside the viewport at both rest and
 * the nearest depth, so spatial travel never clips or shifts the Roll chrome.
 */
export function computeThrowSpatialBounds(
  geometryRadius: number,
  cameraDistance: number,
  aspect = 1,
  fovDegrees = FOV_DEGREES,
): ThrowSpatialBounds {
  const distance = clampHeroCameraDistance(cameraDistance)
  const radius = Number.isFinite(geometryRadius) && geometryRadius > 0 ? geometryRadius : 1
  const safeAspect = Number.isFinite(aspect) ? Math.max(0.5, Math.min(2.5, aspect)) : 1
  const tanHalf = Math.tan((fovDegrees * Math.PI) / 360)
  const restRoom = Math.max(0, VIEW_FIT * tanHalf * distance - radius)
  const roomAt = (z: number) =>
    VIEW_FIT * tanHalf * (distance - z) - (radius * distance) / Math.max(1e-6, distance - z)
  const targetNearRoom = Math.max(0.02 * radius, restRoom * 0.65)
  let zNear = 0
  let low = 0
  let high = Math.min(distance * 0.18, 0.5 * radius)
  if (roomAt(high) >= targetNearRoom) {
    zNear = high
  } else {
    for (let pass = 0; pass < 16; pass += 1) {
      const mid = (low + high) * 0.5
      if (roomAt(mid) >= targetNearRoom) low = mid
      else high = mid
    }
    zNear = low
  }
  const nearRoom = Math.max(0, roomAt(zNear))
  const room = Math.max(0, Math.min(restRoom, nearRoom))
  const zFar = Math.max(0, Math.min(distance * 0.18, restRoom * 1.2))
  return {
    x: room * safeAspect,
    y: room,
    zNear,
    zFar,
  }
}

function coinMode(sides: number): boolean {
  return sides === 2
}

/** Tumble offsets while the response is in flight: bounded back-and-forth travel. */
export function getThrowTumbleSpatialPosition(
  elapsedMs: number,
  sides: number,
  launch: DiceLaunchContext | null | undefined,
  bounds: ThrowSpatialBounds,
): RotationVector {
  // After the budget the die coasts and travels home instead of swinging on (#7413).
  const time = pendingMotionClock(elapsedMs)
  const weight = pendingReturnWeight(elapsedMs)
  const seed = resolveThrowSeed(launch)
  const coin = coinMode(sides)
  const tau = time / SPIN_DURATION_MS
  const lateralAmp = bounds.x * (coin ? vary(seed, 101, 0.35, 0.45) : vary(seed, 101, 0.45, 0.6))
  const verticalAmp = bounds.y * (coin ? vary(seed, 103, 0.55, 0.65) : vary(seed, 103, 0.45, 0.6))
  const lateralOmega = ((Math.PI * 2) / SPIN_DURATION_MS) * vary(seed, 107, 0.6, 0.85)
  const lateralPhase = vary(seed, 109, 0, Math.PI * 2)
  const lateral = 0.5 * lateralAmp * (
    Math.sin(lateralOmega * time + lateralPhase) - Math.sin(lateralPhase)
  ) * Math.cos(lateralPhase)

  const verticalOmega = ((Math.PI * 2) / SPIN_DURATION_MS) * vary(seed, 111, 1.1, 1.5)
  const verticalPhase = vary(seed, 113, 0.25, Math.PI * 0.75)
  const verticalDecay = Math.exp(-1.1 * tau)
  const vertical = 0.5 * verticalAmp * (
    Math.sin(verticalOmega * time + verticalPhase) - Math.sin(verticalPhase)
  ) * verticalDecay

  // Several cycles per envelope with a non-extreme phase, so the anchored
  // swing reaches a meaningful lobe toward AND away from the camera inside
  // the prompt-response tumble window instead of stalling on one side.
  const depthOmega = ((Math.PI * 2) / SPIN_DURATION_MS) * vary(seed, 115, 2.6, 3.2)
  const depthPhase = depthPhaseFor(seed)
  const depthNormalized = 0.5 * (
    Math.sin(depthOmega * time + depthPhase) - Math.sin(depthPhase)
  )
  const depth = depthNormalized >= 0
    ? depthNormalized * bounds.zNear
    : depthNormalized * bounds.zFar

  return { x: lateral * weight, y: vertical * weight, z: depth * weight }
}

export function getThrowTumbleSpatialVelocity(
  elapsedMs: number,
  sides: number,
  launch: DiceLaunchContext | null | undefined,
  bounds: ThrowSpatialBounds,
): RotationVector {
  const dt = 0.25
  const current = getThrowTumbleSpatialPosition(elapsedMs, sides, launch, bounds)
  const next = getThrowTumbleSpatialPosition(elapsedMs + dt, sides, launch, bounds)
  return {
    x: (next.x - current.x) / dt,
    y: (next.y - current.y) / dt,
    z: (next.z - current.z) / dt,
  }
}

/** Height relative to home; negative Y is down in the camera's frame. */
function sampleImpactHeight(progress: number, carry: number, floorDistance: number, apex: number): number {
  // Preserve the handoff's first two derivatives. Accelerate into the lower
  // travel boundary rather than letting a clamp flatten an overshooting wave.
  const contact = THROW_CONTACT_PROGRESS
  const reboundTop = THROW_REBOUND_PROGRESS
  if (progress <= contact) {
    const u = progress / contact
    const drop = u ** 3
    return carry * (1 - drop) ** 3 - floorDistance * drop
  }
  if (progress < reboundTop) {
    const u = (progress - contact) / (reboundTop - contact)
    return apex - (floorDistance + apex) * (1 - u) ** 2
  }
  // Ease through the turning point into rest without snapping to the home pose.
  const u = (progress - reboundTop) / (1 - reboundTop)
  return apex * (1 - u) ** 2 * (1 + 2 * u)
}

/** Build the spatial landing from the exact current offset and velocity to rest. */
export function createThrowSpatialLanding(
  start: RotationVector,
  initialVelocity: RotationVector,
  durationMs: number,
  sides: number,
  launch: DiceLaunchContext | null | undefined,
  bounds: ThrowSpatialBounds,
  initialAcceleration: RotationVector = ZERO_VECTOR,
): ThrowSpatialPlan {
  const duration = Math.max(1, durationMs)
  const seed = resolveThrowSeed(launch)
  const coin = coinMode(sides)
  const scale = Math.max(0.25, Math.min(1, duration / SPIN_DURATION_MS))
  const waveScale = scale * scale
  // The landing depth wave reverses the incoming depth direction so the
  // flight completes its toward/away pair even when the handoff lands mid
  // swing, and stays clamp-safe against the nearer depth bound.
  const depthEnvelope = Math.min(2 * bounds.zNear, bounds.zFar)
  const depthDirection = initialVelocity.z > 1e-7 ? -1
    : initialVelocity.z < -1e-7 ? 1
      : seedUnit(seed, 137) < 0.5 ? -1 : 1
  return {
    duration,
    start,
    initialDelta: {
      x: initialVelocity.x * duration,
      y: initialVelocity.y * duration,
      z: initialVelocity.z * duration,
    },
    initialAcceleration: {
      x: initialAcceleration.x * duration * duration,
      y: initialAcceleration.y * duration * duration,
      z: initialAcceleration.z * duration * duration,
    },
    waves: {
      x: signedVary(seed, 131, 0.55, 0.75) * bounds.x * waveScale,
      y: 0,
      z: depthDirection * vary(seed, 133, 0.5, 0.7) * depthEnvelope * waveScale,
    },
    bounce: vary(seed, 135, 0.32, 0.43) * bounds.y * (coin ? 1.35 : 1),
    bounds,
  }
}

/** Sample the landing offset from home at `elapsedMs` on the shared throw clock. */
export function sampleThrowSpatialLanding(
  plan: ThrowSpatialPlan,
  elapsedMs: number,
): RotationVector {
  const progress = Math.max(0, Math.min(1, elapsedMs / plan.duration))
  if (progress >= 1) return { x: 0, y: 0, z: 0 }
  const s2 = progress * progress
  const s3 = s2 * progress
  const s4 = s3 * progress
  const s5 = s4 * progress
  const h10 = progress - 6 * s3 + 8 * s4 - 3 * s5
  const h20 = 0.5 * s2 - 1.5 * s3 + 1.5 * s4 - 0.5 * s5
  const h01 = 10 * s3 - 15 * s4 + 6 * s5
  const baseScale = 1 - h01
  const window = Math.sin(Math.PI * progress) ** 2
  const x = plan.start.x * baseScale + plan.initialDelta.x * h10 + plan.initialAcceleration.x * h20
    + plan.waves.x * Math.sin(Math.PI * 2 * progress) * window
  const carriedY = plan.start.y * baseScale + plan.initialDelta.y * h10 + plan.initialAcceleration.y * h20
  const y = sampleImpactHeight(progress, carriedY, plan.bounds.y, plan.bounce)
  // Ease incoming depth momentum out over the first quarter so it cannot mask
  // either lobe of the seeded depth wave. The envelope preserves launch derivatives.
  const depthCarry = Math.max(0, 1 - 16 * s2) ** 3
  const z = plan.start.z * baseScale + depthCarry * (plan.initialDelta.z * h10 + plan.initialAcceleration.z * h20)
    + plan.waves.z * Math.sin(Math.PI * 2 * progress) * window
  return {
    x: Math.max(-plan.bounds.x, Math.min(plan.bounds.x, x)),
    y: Math.max(-plan.bounds.y, Math.min(plan.bounds.y, y)),
    z: Math.max(-plan.bounds.zFar, Math.min(plan.bounds.zNear, z)),
  }
}

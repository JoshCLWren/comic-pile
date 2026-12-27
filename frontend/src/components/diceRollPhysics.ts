import type { Quaternion, RotationVector } from './diceThrowMotion'

/**
 * A small rigid-body solver for one convex die (#7522). The die is its real
 * corners: a hit off-centre turns it, friction makes it roll, and it stops on
 * a face. Units are die radii and seconds.
 */
export interface RollBody {
  position: RotationVector
  velocity: RotationVector
  rotation: Quaternion
  /** Angular velocity in radians per second. */
  spin: RotationVector
}

export interface RollSolid {
  corners: readonly RotationVector[]
  radius: number
  inertia: number
  /** Every way to turn the solid that leaves it looking the same. */
  turns: readonly Quaternion[]
}

/** The die stays where `normal . point >= offset`. */
export interface RollSurface {
  normal: RotationVector
  offset: number
  bounce: number
  /** Fastest rebound: a hard landing loses more than a soft one. */
  maxRebound: number
  friction: number
}

export const ROLL_STEP_S = 1 / 180
export const ROLL_GRAVITY = 190
const SOLVER_PASSES = 4
const MAX_CORNERS = 64
/** Slower hits than this stick instead of bouncing, so the die can stop. */
const STICK_SPEED = 3
const AIR_SPIN_LOSS = 0.25
const CONTACT_LOSS = 3.2

const dot = (a: RotationVector, b: RotationVector) => a.x * b.x + a.y * b.y + a.z * b.z

export function rotateVector(q: Quaternion, v: RotationVector): RotationVector {
  const tx = 2 * (q.y * v.z - q.z * v.y)
  const ty = 2 * (q.z * v.x - q.x * v.z)
  const tz = 2 * (q.x * v.y - q.y * v.x)
  return {
    x: v.x + q.w * tx + q.y * tz - q.z * ty,
    y: v.y + q.w * ty + q.z * tx - q.x * tz,
    z: v.z + q.w * tz + q.x * ty - q.y * tx,
  }
}

const cross = (a: RotationVector, b: RotationVector): RotationVector =>
  ({ x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x })
const over = (v: RotationVector, by: number): RotationVector => ({ x: v.x / by, y: v.y / by, z: v.z / by })
const apart = (a: RotationVector, b: RotationVector) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z)

/** Right-handed axes from two directions. */
function axesOf(a: RotationVector, b: RotationVector): [RotationVector, RotationVector, RotationVector] {
  const x = over(a, Math.hypot(a.x, a.y, a.z))
  const c = cross(a, b)
  const z = over(c, Math.hypot(c.x, c.y, c.z))
  return [x, cross(z, x), z]
}

function rotationFromMatrix(m: (row: 'x' | 'y' | 'z', column: 'x' | 'y' | 'z') => number): Quaternion {
  const w = Math.sqrt(Math.max(0, 1 + m('x', 'x') + m('y', 'y') + m('z', 'z'))) / 2
  if (w > 1e-3) {
    return { x: (m('z', 'y') - m('y', 'z')) / (4 * w), y: (m('x', 'z') - m('z', 'x')) / (4 * w), z: (m('y', 'x') - m('x', 'y')) / (4 * w), w }
  }
  // Half a turn: the axis comes from the symmetric part.
  const x = Math.sqrt(Math.max(0, (1 + m('x', 'x')) / 2))
  const y = Math.sqrt(Math.max(0, (1 + m('y', 'y')) / 2)) * (m('x', 'y') < 0 ? -1 : 1)
  const z = Math.sqrt(Math.max(0, (1 + m('z', 'z')) / 2)) * (m('x', 'z') < 0 || (x < 1e-3 && m('y', 'z') < 0) ? -1 : 1)
  return { x, y, z, w: 0 }
}

/** Match two corners to every other such pair and keep the turns that match them all. */
function findTurns(corners: readonly RotationVector[]): Quaternion[] {
  const [first] = corners
  const second = corners.find((corner) => first && Math.hypot(...Object.values(cross(first, corner))) > 0.1)
  if (!first || !second) return [{ x: 0, y: 0, z: 0, w: 1 }]
  const from = axesOf(first, second)
  const gap = apart(first, second)
  const same = (a: RotationVector, b: RotationVector) =>
    Math.abs(Math.hypot(a.x, a.y, a.z) - Math.hypot(b.x, b.y, b.z)) < 5e-3
  const turns: Quaternion[] = []
  for (const a of corners) {
    if (!same(a, first)) continue
    for (const b of corners) {
      if (!same(b, second) || Math.abs(apart(a, b) - gap) > 5e-3) continue
      const to = axesOf(a, b)
      const rotation = rotationFromMatrix((row, column) => to.reduce((sum, axis, i) => sum + axis[row] * from[i][column], 0))
      const fits = corners.every((corner) => {
        const moved = rotateVector(rotation, corner)
        return corners.some((other) => apart(other, moved) < 0.02)
      })
      if (fits) turns.push(rotation)
    }
  }
  return turns
}

/** Merge the mesh's repeated vertices into the die's real corners. */
export function createRollSolid(points: Iterable<RotationVector>): RollSolid {
  const unique = new Map<string, RotationVector>()
  let radius = 0
  for (const point of points) {
    const length = Math.hypot(point.x, point.y, point.z)
    if (!Number.isFinite(length)) continue
    unique.set([point.x, point.y, point.z].map((n) => Math.round(n * 1e3)).join(), point)
    radius = Math.max(radius, length)
  }
  const outer = [...unique.values()].filter((point) => Math.hypot(point.x, point.y, point.z) > radius * 0.55)
  // A coin's rim has far more points than the solver needs: keep every eighth
  // spoke, so that it stays the same coin whichever way it is turned.
  const spoke = (point: RotationVector) => Math.round((Math.atan2(point.y, point.x) * 32) / Math.PI)
  const corners = outer.length > MAX_CORNERS ? outer.filter((point) => Math.abs(spoke(point)) % 8 === 0) : outer
  return { corners, radius: radius || 1, inertia: 0.32 * (radius || 1) ** 2, turns: findTurns(corners) }
}

export function cloneBody(body: RollBody): RollBody {
  return {
    position: { ...body.position }, velocity: { ...body.velocity },
    rotation: { ...body.rotation }, spin: { ...body.spin },
  }
}

interface Contact { arm: RotationVector; target: number; push: number; drag: number }

function applyImpulse(body: RollBody, arm: RotationVector, direction: RotationVector, size: number, inertia: number) {
  body.velocity.x += direction.x * size
  body.velocity.y += direction.y * size
  body.velocity.z += direction.z * size
  body.spin.x += (arm.y * direction.z - arm.z * direction.y) * size / inertia
  body.spin.y += (arm.z * direction.x - arm.x * direction.z) * size / inertia
  body.spin.z += (arm.x * direction.y - arm.y * direction.x) * size / inertia
}

const velocityAt = ({ velocity: v, spin: w }: RollBody, arm: RotationVector): RotationVector => ({
  x: v.x + w.y * arm.z - w.z * arm.y,
  y: v.y + w.z * arm.x - w.x * arm.z,
  z: v.z + w.x * arm.y - w.y * arm.x,
})

function effectiveMass(arm: RotationVector, direction: RotationVector, inertia: number): number {
  const x = arm.y * direction.z - arm.z * direction.y
  const y = arm.z * direction.x - arm.x * direction.z
  const z = arm.x * direction.y - arm.y * direction.x
  return 1 / (1 + (x * x + y * y + z * z) / inertia)
}

/** Advance one step in place. Returns the index of each surface it touched. */
export function stepRollBody(body: RollBody, solid: RollSolid, surfaces: readonly RollSurface[]): number[] {
  const dt = ROLL_STEP_S
  const { position: p, velocity: v, rotation: q, spin: w } = body
  v.z -= ROLL_GRAVITY * dt
  p.x += v.x * dt; p.y += v.y * dt; p.z += v.z * dt
  const half = dt / 2
  const next = {
    x: q.x + half * (w.x * q.w + w.y * q.z - w.z * q.y),
    y: q.y + half * (w.y * q.w + w.z * q.x - w.x * q.z),
    z: q.z + half * (w.z * q.w + w.x * q.y - w.y * q.x),
    w: q.w - half * (w.x * q.x + w.y * q.y + w.z * q.z),
  }
  const length = Math.hypot(next.x, next.y, next.z, next.w)
  q.x = next.x / length; q.y = next.y / length; q.z = next.z / length; q.w = next.w / length

  const touched: number[] = []
  let arms: RotationVector[] | null = null
  for (let s = 0; s < surfaces.length; s += 1) {
    const { normal, offset, bounce, maxRebound, friction } = surfaces[s]
    const height = dot(normal, p) - offset
    if (height > solid.radius) continue
    arms ??= solid.corners.map((corner) => rotateVector(q, corner))
    const contacts: Contact[] = []
    let deepest = 0
    for (const arm of arms) {
      const depth = -(height + dot(normal, arm))
      if (depth <= 0) continue
      deepest = Math.max(deepest, depth)
      const approach = dot(normal, velocityAt(body, arm))
      contacts.push({ arm, target: approach < -STICK_SPEED ? Math.min(maxRebound, -bounce * approach) : 0, push: 0, drag: 0 })
    }
    if (contacts.length === 0) continue
    touched.push(s)
    for (let pass = 0; pass < SOLVER_PASSES; pass += 1) {
      for (const contact of contacts) {
        const speed = dot(normal, velocityAt(body, contact.arm))
        const wanted = contact.push + (contact.target - speed) * effectiveMass(contact.arm, normal, solid.inertia)
        const push = Math.max(0, wanted)
        applyImpulse(body, contact.arm, normal, push - contact.push, solid.inertia)
        contact.push = push

        const slide = velocityAt(body, contact.arm)
        const along = dot(normal, slide)
        const tangent = { x: slide.x - normal.x * along, y: slide.y - normal.y * along, z: slide.z - normal.z * along }
        const slip = Math.hypot(tangent.x, tangent.y, tangent.z)
        if (slip < 1e-6) continue
        const direction = { x: tangent.x / slip, y: tangent.y / slip, z: tangent.z / slip }
        const room = friction * contact.push - contact.drag
        const drag = Math.max(0, Math.min(room, slip * effectiveMass(contact.arm, direction, solid.inertia)))
        applyImpulse(body, contact.arm, direction, -drag, solid.inertia)
        contact.drag += drag
      }
    }
    const lift = deepest * 0.6
    p.x += normal.x * lift; p.y += normal.y * lift; p.z += normal.z * lift
  }
  const loss = Math.exp(-dt * (touched.includes(0) ? CONTACT_LOSS : AIR_SPIN_LOSS))
  w.x *= loss; w.y *= loss; w.z *= loss
  if (touched.includes(0)) { v.x *= loss; v.y *= loss }
  return touched
}

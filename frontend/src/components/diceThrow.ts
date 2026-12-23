import {
  cloneBody, createRollSolid, ROLL_STEP_S, rotateVector, stepRollBody,
  type RollBody, type RollSolid, type RollSurface,
} from './diceRollPhysics'
import { THROW_NUMBERS } from './diceThrowNumbers'
import {
  quaternionAngleBetween, quaternionConjugate, quaternionExp, quaternionMultiply, quaternionNormalize,
  type Quaternion, type RotationVector,
} from './diceThrowMotion'

/**
 * One throw of the die (#7522), as a person does it. The die is held over the
 * table until the answer is known, thrown once, and left where it stops; the camera
 * goes to it. Nothing touches the die after it leaves the hand. A solid looks
 * the same to physics whichever face is where, so a good throw is planned first
 * and the die is then held the way round that puts the winning face on top.
 */

/** How far the table lies behind the hand, in die radii. */
export const TABLE_DEPTH = 8
/** An answer this late is reported to the reader. */
export const PENDING_AFTER_MS = 6000
/** The arm goes back and forward; the die leaves the hand at the end. */
export const WIND_UP_MS = 170
/** The camera goes to the die after it has stopped. */
export const APPROACH_MS = 360
const REST_BEAT_MS = 150
/** The table leans back while the die is picked up, before anything is thrown. */
const LEAN_MS = 340
/** The arm starts to move so that the die leaves the hand as the table comes to rest. */
const HOLD_MS = 230
const FLING_S = 0.09
const STEP_MS = ROLL_STEP_S * 1000
/** Throws tried out per frame, and tries before a plainer one will do. */
const TRIES_PER_FRAME = 20
const MAX_TRIES = 1200
/** Plans matched to the winning face per frame. */
const AIMS_PER_FRAME = 5
/** A die stops a little crooked; this much still reads as upright. */
const CROOKED = 0.26
/** Share of the roll after which the die must still have an edge to tip over. */
const LATE = 0.62
const MAX_ROLL_STEPS = Math.ceil(1.9 / ROLL_STEP_S)

const HAND_DISTANCE = 7
/** Straight above the table; the idle die is `HAND_DISTANCE` in front of the camera. */
export const ABOVE: DieView = { tilt: 0, distance: HAND_DISTANCE + TABLE_DEPTH, x: 0, y: 0 }
/** A player looking down at the table, from the pick-up until the die lies still. */
const LEAN = (30 * Math.PI) / 180
const AT_TABLE: DieView = { tilt: LEAN, distance: 12.2, x: 0, y: 0 }
const CLOSE_DISTANCE = 9.4
/** Nearly overhead at the end, so the top face is plainly the one that won. */
const CLOSE_LEAN = (10 * Math.PI) / 180
/** The held die is a little farther from the reader than the idle one, and low in the view. */
const HOLD_DISTANCE = 8.4
const HOLD_LOW = 0.45

export interface DiePose { position: RotationVector; rotation: Quaternion }
/** Camera: how far it leans back from straight above, and the table point it looks at. */
export interface DieView { tilt: number; distance: number; x: number; y: number }
export interface DieFrame extends DiePose { view: DieView; /** 0 for the idle die, 1 once it is over the table. */ thrown: number }

export interface DieThrowSetup {
  plans: ThrowPlans
  /** Rotation that shows each face upright to the reader. */
  faces: ReadonlyMap<number, Quaternion>
  /** Half the visible table, in die radii. */
  table: { x: number; y: number }
  seed: number
}

type Random = () => number
function randomFrom(seed: number): Random {
  let state = (seed ^ 0x9e3779b9) >>> 0
  return () => {
    state = (state + 0x6d2b79f5) >>> 0
    let t = Math.imul(state ^ (state >>> 15), 1 | state)
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
}
const between = (random: Random, low: number, high: number) => low + (high - low) * random()
const smooth = (t: number) => { const u = Math.max(0, Math.min(1, t)); return u * u * u * (u * (6 * u - 15) + 10) }
const mix = (a: number, b: number, t: number) => a * (1 - t) + b * t
const mixVector = (a: RotationVector, b: RotationVector, t: number): RotationVector =>
  ({ x: mix(a.x, b.x, t), y: mix(a.y, b.y, t), z: mix(a.z, b.z, t) })
const mixView = (a: DieView, b: DieView, t: number): DieView =>
  ({ tilt: mix(a.tilt, b.tilt, t), distance: mix(a.distance, b.distance, t), x: mix(a.x, b.x, t), y: mix(a.y, b.y, t) })
const scaled = (v: RotationVector, by: number): RotationVector => ({ x: v.x * by, y: v.y * by, z: v.z * by })
const turn = (axis: 'x' | 'z', angle: number): Quaternion =>
  ({ x: 0, y: 0, z: 0, [axis]: Math.sin(angle / 2), w: Math.cos(angle / 2) })

export function slerp(a: Quaternion, b: Quaternion, amount: number): Quaternion {
  let cos = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w
  const sign = cos < 0 ? -1 : 1
  cos *= sign
  const angle = Math.acos(Math.min(1, cos))
  const [from, to] = angle < 1e-4 ? [1 - amount, amount]
    : [Math.sin((1 - amount) * angle) / Math.sin(angle), Math.sin(amount * angle) / Math.sin(angle)]
  return quaternionNormalize({
    x: a.x * from + b.x * to * sign, y: a.y * from + b.y * to * sign,
    z: a.z * from + b.z * to * sign, w: a.w * from + b.w * to * sign,
  })
}

const TABLE: RollSurface = {
  normal: { x: 0, y: 0, z: 1 }, offset: -TABLE_DEPTH, bounce: 0.66, maxRebound: 25, friction: 0.42,
}

interface Roll { release: RollBody; frames: DiePose[]; hops: number[] }

/** Follow a thrown die to rest. Null when it does not stop, or not like a good throw. */
function roll(release: RollBody, solid: RollSolid): Roll | null {
  const body = cloneBody(release)
  const frames: DiePose[] = [{ position: { ...body.position }, rotation: { ...body.rotation } }]
  const hops: number[] = []
  let top = 0
  let landed = false
  let still = 0
  for (let step = 0; step < MAX_ROLL_STEPS; step += 1) {
    const hit = stepRollBody(body, solid, [TABLE]).length > 0
    frames.push({ position: { ...body.position }, rotation: { ...body.rotation } })
    const height = body.position.z + TABLE_DEPTH
    if (hit) {
      if (landed && top - height > 0.12) hops.push(top - height)
      landed = true
      top = height
    } else if (landed) top = Math.max(top, height)
    const slow = Math.hypot(body.velocity.x, body.velocity.y, body.velocity.z) < 0.7
      && Math.hypot(body.spin.x, body.spin.y, body.spin.z) < 0.7
    still = hit && slow ? still + 1 : 0
    if (still === 5) return { release, frames: frames.slice(0, -4), hops }
  }
  return null
}

/** The place in front of the camera where the die is held. */
function handOf(view: DieView, reach: number, low: number): RotationVector {
  const [sin, cos] = [Math.sin(view.tilt), Math.cos(view.tilt)]
  const away = view.distance - reach
  return { x: view.x, y: view.y - away * sin - low * cos, z: away * cos - low * sin - TABLE_DEPTH }
}
const HAND = handOf(AT_TABLE, HOLD_DISTANCE, HOLD_LOW)

/** Close in on the resting die, but never show past the edge of the wall. */
function viewOfRest(rest: { x: number; y: number }, table: { x: number; y: number }, sides: number): DieView {
  // A four-sided die shows its face on the side, not on top.
  const tilt = sides === 4 ? LEAN : CLOSE_LEAN
  const half = Math.atan(table.y / ABOVE.distance)
  const reach = CLOSE_DISTANCE * Math.sin(half)
  const [low, high] = [reach / Math.cos(tilt - half) - table.y, table.y - reach / Math.cos(tilt + half)]
  const wide = Math.max(0, table.x * (1 - (CLOSE_DISTANCE / ABOVE.distance) * 1.15))
  return {
    tilt, distance: CLOSE_DISTANCE,
    x: Math.max(-wide, Math.min(wide, rest.x)),
    y: low > high ? (low + high) / 2 : Math.max(low, Math.min(high, rest.y)),
  }
}

/** Whether a die at this place is inside the stage, seen from this view. */
function isInView(at: RotationVector, view: DieView, table: { x: number; y: number }, margin = 0.8): boolean {
  const [sin, cos] = [Math.sin(view.tilt), Math.cos(view.tilt)]
  const [x, y, z] = [at.x - view.x, at.y - view.y + view.distance * sin, at.z + TABLE_DEPTH - view.distance * cos]
  const depth = y * sin - z * cos
  const across = (Math.abs(x) + margin) / depth
  const upward = (Math.abs(y * cos + z * sin) + margin) / depth
  return across < table.x / ABOVE.distance && upward < table.y / ABOVE.distance
}

/** Height of a face's normal, given the rotation that shows that face. */
function faceHeight(rotation: Quaternion, shown: Quaternion): number {
  return rotateVector(rotation, rotateVector(quaternionConjugate(shown), { x: 0, y: 0, z: 1 })).z
}

/** A coin is flipped, not rolled: up, and over and over before it comes down. */
function tossOf(random: Random): RollBody {
  return {
    position: { ...HAND },
    velocity: { x: 0, y: between(random, 2.5, 6), z: between(random, 27, 32) },
    rotation: quaternionNormalize({ x: random() - 0.5, y: random() - 0.5, z: random() - 0.5, w: random() - 0.5 }),
    spin: { x: -between(random, 48, 60), y: between(random, -2, 2), z: between(random, -2, 2) },
  }
}

/** One way to let the die go; the same number always gives the same throw. */
export function releaseOf(number: number, sides: number): RollBody {
  const random = randomFrom(number)
  if (sides === 2) return tossOf(random)
  const speed = between(random, 4, 12)
  const top = between(random, 9, 20)
  return {
    position: { ...HAND },
    velocity: { x: 0, y: speed, z: between(random, -4, 5) },
    rotation: quaternionNormalize({ x: random() - 0.5, y: random() - 0.5, z: random() - 0.5, w: random() - 0.5 }),
    // Mostly the way the die travels, as it leaves the fingers.
    spin: { x: -top, y: between(random, -3, 3), z: between(random, -3, 3) },
  }
}

function knownThrows(sides: number): readonly number[] {
  switch (sides) {
    case 2: case 4: case 6: case 8: case 10: case 12: case 20: return THROW_NUMBERS[sides]
    default: return []
  }
}

/** Whether this throw of this die is one worth showing. */
export function isShowThrow(number: number, solid: RollSolid, sides: number): boolean {
  const plan = roll(releaseOf(number, sides), solid)
  return plan !== null && isCleanRoll(plan, sides) && (sides === 2 || tipsLate(plan))
}

/**
 * Good throws for one die: first the ones listed in `diceThrowNumbers.ts`, in an
 * order of their own for every tap, then new ones.
 */
export class ThrowPlans {
  readonly good: Roll[] = []
  /** Rolls that behave, but show their face early; only a reserve. */
  readonly plain: Roll[] = []
  spare: Roll | null = null
  tries = 0
  readonly solid: RollSolid
  private readonly known: readonly number[]
  private readonly first: number
  private readonly sides: number

  constructor(solid: RollSolid, sides: number, seed: number) {
    this.solid = solid
    this.first = seed >>> 0
    this.sides = sides
    // Another order for every tap, so the rolls keep changing.
    const random = randomFrom(seed)
    this.known = knownThrows(sides).map((number) => ({ number, at: random() }))
      .sort((a, b) => a.at - b.at).map(({ number }) => number)
  }

  work(count: number): void {
    const { known, first, sides } = this
    for (let done = 0; done < count; done += 1) {
      const number = this.tries < known.length ? known[this.tries] : first + this.tries
      this.tries += 1
      const plan = roll(releaseOf(number, sides), this.solid)
      if (!plan) continue
      this.spare ??= plan
      if (!isCleanRoll(plan, sides)) continue
      if (sides === 2 || tipsLate(plan)) this.good.push(plan)
      else if (this.plain.length < 48) this.plain.push(plan)
    }
  }
}

export class DieThrow {
  private readonly setup: DieThrowSetup
  private readonly start: DieFrame
  private readonly turning: RotationVector
  private readonly offset: RotationVector
  private heldAt = 0
  private throwing: Roll | null = null
  private wanted: number | null = null
  private aimed = 0
  private triesAtLand = 0
  private turnedToFace = false

  constructor(setup: DieThrowSetup, start: DiePose, from: DieView = ABOVE) {
    this.setup = setup
    this.start = { ...start, view: from, thrown: 0 }
    const eye = handOf(from, HAND_DISTANCE, 0)
    this.offset = { x: start.position.x - eye.x, y: start.position.y - eye.y, z: start.position.z - eye.z }
    const random = randomFrom(setup.seed)
    const around = between(random, 0, Math.PI * 2)
    this.turning = { x: Math.cos(around) * 0.8, y: Math.sin(around) * 0.8, z: between(random, -0.5, 0.5) }
  }

  /** The roll itself ended on the winning face. */
  get landedOnFace(): boolean { return this.throwing !== null && !this.turnedToFace }
  /** Heights of the bounces, in die radii. */
  get hops(): readonly number[] { return this.throwing?.hops ?? [] }
  get releasedAt(): number { return this.throwing ? this.heldAt + WIND_UP_MS : Infinity }
  /** The die lies still from here on. */
  get stopsAt(): number { return this.throwing ? this.releasedAt + (this.throwing.frames.length - 1) * STEP_MS : Infinity }
  get endsAt(): number { return this.stopsAt + REST_BEAT_MS + APPROACH_MS }

  /** Lifted over the table, turning over as gently as the idle die, until the answer is in. */
  private held(elapsed: number): DiePose {
    const seconds = Math.max(0, elapsed) / 1000
    const lifted = smooth(elapsed / LEAN_MS)
    const hand = handOf(this.viewAt(elapsed), mix(HAND_DISTANCE, HOLD_DISTANCE, lifted), HOLD_LOW * lifted)
    const angle = 0.8 * (seconds - 0.2 * (1 - Math.exp(-seconds / 0.2)))
    return {
      // Where it was picked up, as seen by the camera, fades out as it is lifted.
      position: { x: hand.x + this.offset.x * (1 - lifted), y: hand.y + this.offset.y * (1 - lifted), z: hand.z + this.offset.z * (1 - lifted) },
      rotation: quaternionMultiply(quaternionExp(scaled(this.turning, angle)), this.start.rotation),
    }
  }

  /** The table leans back as the die is picked up, and stays so. */
  private viewAt(elapsed: number): DieView {
    return mixView(this.start.view, AT_TABLE, smooth(elapsed / LEAN_MS))
  }

  /** Everything on screen `elapsed` ms after the tap. */
  sample(elapsed: number): DieFrame {
    const view = this.viewAt(elapsed)
    const near = smooth(elapsed / LEAN_MS)
    const { throwing } = this
    if (!throwing) this.prepare(elapsed)
    if (!throwing || elapsed < this.heldAt) return { ...this.held(elapsed), view, thrown: near }
    const since = elapsed - this.releasedAt
    if (since < 0) return { ...this.windUp(elapsed - this.heldAt, throwing.release), view, thrown: near }
    const { frames } = throwing
    const index = Math.min(frames.length - 1, Math.floor(since / STEP_MS))
    const next = frames[Math.min(frames.length - 1, index + 1)]
    const part = Math.min(1, since / STEP_MS - index)
    const last = frames[frames.length - 1].position
    const close = viewOfRest(last, this.setup.table, this.setup.faces.size)
    return {
      position: mixVector(frames[index].position, next.position, part),
      rotation: slerp(frames[index].rotation, next.rotation, part),
      view: mixView(AT_TABLE, close, smooth((elapsed - this.stopsAt - REST_BEAT_MS) / APPROACH_MS)),
      thrown: 1,
    }
  }

  /** The hand turns the die, goes back, and flings it: at the end pose and speed are the throw's own. */
  private windUp(elapsed: number, release: RollBody): DiePose {
    const seconds = elapsed / 1000
    const lead = seconds - (WIND_UP_MS / 1000 - FLING_S)
    const back = lead > 0 ? (lead * lead - FLING_S * FLING_S) / (2 * FLING_S) : -FLING_S / 2
    const held = this.held(this.heldAt + elapsed)
    const blend = smooth(elapsed / (WIND_UP_MS * 0.85))
    const swing = scaled(release.velocity, back)
    return {
      position: mixVector(held.position, {
        x: release.position.x + swing.x, y: release.position.y + swing.y, z: release.position.z + swing.z,
      }, blend),
      rotation: slerp(held.rotation, quaternionMultiply(quaternionExp(scaled(release.spin, back)), release.rotation), blend),
    }
  }

  /** The answer is in: the die leaves the hand as soon as a throw onto `face` is found. */
  land(face: number): void {
    if (!this.setup.faces.has(face)) throw new Error(`The die has no face ${face}`)
    this.wanted = face
    this.triesAtLand = this.setup.plans.tries
  }

  /** A little planning per frame while the die is in the hand, so it never holds up a frame. */
  private prepare(elapsed: number): void {
    const { plans, faces } = this.setup
    const shown = this.wanted === null || elapsed < HOLD_MS ? undefined : faces.get(this.wanted)
    if (!shown) {
      if (plans.good.length < TRIES_PER_FRAME) plans.work(4)
      return
    }
    if (this.aimed >= plans.good.length) plans.work(TRIES_PER_FRAME)
    const next = plans.good.slice(this.aimed, this.aimed + AIMS_PER_FRAME)
    this.aimed += next.length
    let chosen = this.aim(next, shown)
    if (!chosen && (this.aimed < plans.good.length || plans.tries - this.triesAtLand < MAX_TRIES)) return
    chosen ??= this.aim(plans.good, shown, 0.7)
      ?? this.aim(plans.plain, shown) ?? this.aim(plans.plain, shown, 0.7)
    this.turnedToFace = chosen === null
    this.throwing = chosen ?? this.turnOnto(plans.spare, shown)
    this.heldAt = Math.max(0, elapsed)
  }

  /**
   * The same rolls with the die held another way round, and thrown in another
   * direction, so that one of them stops with `shown` toward the reader.
   */
  private aim(rolls: readonly Roll[], shown: Quaternion, slack = CROOKED): Roll | null {
    const { faces, plans: { solid }, table } = this.setup
    const hand = HAND
    // How far the best resting pose still is from the reader's view of the face.
    const lean = faces.size === 4 ? 0.71 : LEAN
    const lowest = faces.size === 4 ? 0.2 : 0.99
    const wanted = quaternionMultiply(turn('x', LEAN), shown)
    const choices: Array<{ release: RollBody; cost: number }> = []
    for (const { frames, release } of rolls) {
      const rest = frames[frames.length - 1]
      for (const swap of solid.turns) {
        const ends = quaternionMultiply(rest.rotation, swap)
        if (faceHeight(ends, shown) < lowest) continue
        for (let step = 0; step < 48; step += 1) {
          const heading = turn('z', (step * Math.PI) / 24)
          const off = quaternionAngleBetween(quaternionMultiply(heading, ends), wanted) - lean
          if (off > slack) continue
          const place = ({ position }: DiePose) => {
            const moved = rotateVector(heading, { x: position.x - hand.x, y: position.y - hand.y, z: 0 })
            return { x: moved.x + hand.x, y: moved.y + hand.y }
          }
          const end = place(rest)
          if (Math.abs(end.x) > table.x * 0.4 || end.y < -1 || end.y > table.y * 0.42) continue
          if (!isInView({ ...end, z: rest.position.z }, viewOfRest(end, table, faces.size), table, 0.95)) continue
          const outside = frames.some((frame, at) => {
            if (at % 6 !== 0) return false
            const { x, y } = place(frame)
            // A tossed coin may pass the top edge for a moment.
            return !isInView({ x, y, z: frame.position.z }, AT_TABLE, table, faces.size === 2 ? 0.1 : 0.8)
          })
          if (outside) continue
          choices.push({
            cost: Math.abs(end.y - 0.2) * 0.3 + Math.abs(end.x) * 0.25 + Math.max(0, off - 0.12) * 2,
            release: {
              position: { ...hand },
              velocity: rotateVector(heading, release.velocity),
              rotation: quaternionNormalize(quaternionMultiply(heading, quaternionMultiply(release.rotation, swap))),
              spin: rotateVector(heading, release.spin),
            },
          })
        }
      }
    }
    choices.sort((a, b) => a.cost - b.cost)
    for (const { release } of choices.slice(0, 12)) {
      // The die that is really thrown is followed again; only what it does counts.
      const real = roll(release, solid)
      if (!real || !isCleanRoll(real, faces.size)) continue
      const stopped = real.frames[real.frames.length - 1].rotation
      if (faceHeight(stopped, shown) >= lowest && quaternionAngleBetween(stopped, wanted) < lean + slack + 0.1) return real
    }
    return null
  }

  /** Only for a solid without a planned throw: turn the die as it rolls. */
  private turnOnto(plan: Roll | null, shown: Quaternion): Roll {
    const still = { x: 0, y: 0, z: 0, w: 1 }
    const none = { x: 0, y: 0, z: 0 }
    const release = plan?.release ?? { position: { ...HAND }, velocity: none, rotation: still, spin: none }
    const frames = plan?.frames ?? [{ position: { ...HAND, z: -TABLE_DEPTH + 1 }, rotation: still }]
    const last = frames[frames.length - 1].rotation
    const fix = quaternionMultiply(shown, quaternionConjugate(last))
    return {
      release, hops: plan?.hops ?? [],
      frames: frames.map((frame, index) => ({
        position: frame.position,
        rotation: quaternionMultiply(slerp(still, fix, smooth(index / Math.max(1, frames.length - 1))), frame.rotation),
      })),
    }
  }
}

/**
 * Three clear bounces, each smaller than the last, onward across the table
 * without turning back, and a stop in good time.
 */
function isCleanRoll({ hops, frames }: Roll, sides: number): boolean {
  const seconds = (frames.length - 1) * ROLL_STEP_S
  const [from, to] = [frames[0].position, frames[frames.length - 1].position]
  const ground = Math.hypot(to.x - from.x, to.y - from.y)
  const good = hops.length >= 3 && hops[0] > 0.7 && hops[0] < 2 && hops[1] > 0.25 && hops[1] < hops[0] * 0.7 && hops[2] > 0.06
    && hops.every((hop, index) => index === 0 || hop < hops[index - 1] * 1.05)
    // A coin spends longer in the air and lands closer.
    && seconds > 0.85 && (sides === 2 ? seconds < 1.65 && ground > 1 : seconds < 1.45 && ground > 2) && ground < 3.3
  if (!good) return false
  const [x, y] = [(to.x - from.x) / ground, (to.y - from.y) / ground]
  let farthest = 0
  return frames.every(({ position }, index) => {
    if (index % 6 !== 0) return true
    const along = (position.x - from.x) * x + (position.y - from.y) * y
    const aside = Math.abs((position.x - from.x) * y - (position.y - from.y) * x)
    farthest = Math.max(farthest, along)
    return aside < 1.2 && along > farthest - 0.5
  })
}

/** The die is still tipping over late in the roll, so its face stays open until the end. */
function tipsLate({ frames }: Roll): boolean {
  const late = frames[Math.floor((frames.length - 1) * LATE)]
  return quaternionAngleBetween(late.rotation, frames[frames.length - 1].rotation) > 0.75
}

export function solidOfGeometry(points: { count: number; getX(i: number): number; getY(i: number): number; getZ(i: number): number }): RollSolid {
  return createRollSolid(Array.from({ length: points.count }, (_, i) => ({ x: points.getX(i), y: points.getY(i), z: points.getZ(i) })))
}

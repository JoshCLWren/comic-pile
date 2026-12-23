import { describe, expect, it } from 'vitest'
import { buildDieSurface } from '../components/diceGeometry'
import { getSettledFaceRotation } from '../components/diceMotion'
import { getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { rotateVector } from '../components/diceRollPhysics'
import {
  APPROACH_MS, DieThrow, isShowThrow, PENDING_AFTER_MS, solidOfGeometry, TABLE_DEPTH, ThrowPlans, WIND_UP_MS,
} from '../components/diceThrow'
import { THROW_NUMBERS } from '../components/diceThrowNumbers'
import {
  createDiceLaunchContext, quaternionAngleBetween, quaternionFromEuler, resolveThrowSeed,
} from '../components/diceThrowMotion'
import type { DiceSide } from '../components/diceTypes'

const FRAME = 1000 / 60
const START = { position: { x: 0, y: 0, z: 0 }, rotation: quaternionFromEuler({ x: 0.4, y: 0.7, z: -0.2 }) }
const SIDES = [2, 4, 6, 8, 10, 12, 20] as const
/** Half the visible table of a phone and of a desktop stage. */
const PHONE = { x: 2.9, y: 4.3 }
const DESKTOP = { x: 5.3, y: 3.05 }

function die(sides: DiceSide) {
  const cols = Math.ceil(Math.sqrt(sides))
  const { geometry, frames } = buildDieSurface(sides, {
    ...getDiceRenderConfigForSides(sides), cols, rows: Math.ceil(sides / cols),
  }, true)
  const faces = new Map(Array.from({ length: sides }, (_, index) =>
    [index + 1, quaternionFromEuler(getSettledFaceRotation(index + 1, sides, null, frames))]))
  return { solid: solidOfGeometry(geometry.getAttribute('position')), faces }
}

function hold(sides: DiceSide, seed: number, table = PHONE) {
  const { solid, faces } = die(sides)
  const plans = new ThrowPlans(solid, sides, seed)
  return { motion: new DieThrow({ plans, faces, table, seed }, START), solid, faces }
}

/** Play from the tap, with the answer in at `answerAt`, until the die has been thrown. */
function throwDie(sides: DiceSide, seed: number, face: number, answerAt = 300, table = PHONE) {
  const held = hold(sides, seed, table)
  let at = 0
  for (; at < answerAt; at += FRAME) held.motion.sample(at)
  held.motion.land(face)
  for (; held.motion.stopsAt === Infinity && at < answerAt + 5_000; at += FRAME) held.motion.sample(at)
  return held
}

const apart = (a: { x: number; y: number; z: number }, b: { x: number; y: number; z: number }) =>
  Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z)

describe('a rolled die (#7522)', () => {
  it.each(SIDES)('d%i stops with the winning face up, by the roll alone', (sides) => {
    for (const [seed, table] of [[11, PHONE], [4242, PHONE], [77, DESKTOP], [987, DESKTOP]] as const) {
      const face = 1 + (seed % sides)
      const { motion, faces } = throwDie(sides, seed, face, 300, table)
      const label = `d${sides} seed ${seed}`
      expect(motion.landedOnFace, label).toBe(true)
      const shown = faces.get(face) ?? START.rotation
      const normal = rotateVector({ x: -shown.x, y: -shown.y, z: -shown.z, w: shown.w }, { x: 0, y: 0, z: 1 })
      const heights = [...faces.values()].map((other) => rotateVector(
        motion.sample(motion.stopsAt).rotation,
        rotateVector({ x: -other.x, y: -other.y, z: -other.z, w: other.w }, { x: 0, y: 0, z: 1 }),
      ).z)
      const mine = rotateVector(motion.sample(motion.stopsAt).rotation, normal).z
      // A four-sided die has no top face: any face but the bottom one shows.
      expect(mine, label).toBeGreaterThan(sides === 4 ? 0.2 : Math.max(...heights) - 0.01)
    }
  })

  it('bounces like a die: every hop is smaller, it covers ground and is down in good time', () => {
    for (const seed of [1, 2, 3, 4, 5, 6]) {
      const { motion } = throwDie(6, seed, 1 + (seed % 6))
      const label = `seed ${seed}`
      expect(motion.hops.length, label).toBeGreaterThanOrEqual(2)
      expect(motion.hops[0], label).toBeGreaterThan(0.7)
      motion.hops.slice(1).forEach((hop, index) => expect(hop, label).toBeLessThan(motion.hops[index] * 1.05))
      const roll = motion.stopsAt - motion.releasedAt
      expect(roll, label).toBeGreaterThan(800)
      expect(roll, label).toBeLessThan(1_600)
      const [from, to] = [motion.sample(motion.releasedAt).position, motion.sample(motion.stopsAt).position]
      expect(Math.hypot(to.x - from.x, to.y - from.y), label).toBeGreaterThan(2)
    }
  })

  it('flips a coin over at least four times before it comes down', () => {
    for (const seed of [1, 2, 3, 4]) {
      const { motion } = throwDie(2, seed, 1 + (seed % 2))
      let turned = 0
      let last = motion.sample(motion.releasedAt)
      for (let at = motion.releasedAt + 4; at < motion.stopsAt; at += 4) {
        const next = motion.sample(at)
        if (next.position.z < -TABLE_DEPTH + 1) break
        turned += quaternionAngleBetween(last.rotation, next.rotation)
        last = next
      }
      expect(turned / Math.PI, `seed ${seed}: turns from one side to the other`).toBeGreaterThan(4)
      expect(motion.landedOnFace, `seed ${seed}`).toBe(true)
    }
  })

  it('is not touched in the air: between hits only gravity changes its speed', () => {
    const { motion } = throwDie(6, 21, 4)
    let checked = 0
    for (let at = motion.releasedAt + 5; at < motion.stopsAt - 60; at += 12) {
      const [a, b, c] = [0, 12, 24].map((later) => motion.sample(at + later).position)
      if (Math.min(a.z, b.z, c.z) < -TABLE_DEPTH + 1.1) continue
      checked += 1
      expect(c.x - b.x - (b.x - a.x), `${at} sideways`).toBeCloseTo(0, 2)
      expect(c.y - b.y - (b.y - a.y), `${at} along`).toBeCloseTo(0, 2)
      expect(c.z - b.z, `${at} falls faster`).toBeLessThan(b.z - a.z)
    }
    expect(checked).toBeGreaterThan(8)
  })

  it('never moves again after it stops; only the camera goes to it', () => {
    for (const sides of SIDES) {
      const { motion } = throwDie(sides, 5, 2)
      const rest = motion.sample(motion.stopsAt)
      const shown = motion.sample(motion.endsAt + 1)
      expect(apart(shown.position, rest.position), `d${sides}`).toBeLessThan(1e-9)
      expect(quaternionAngleBetween(shown.rotation, rest.rotation), `d${sides}`).toBeLessThan(1e-6)
      expect(shown.view.distance).toBeLessThan(rest.view.distance)
      expect(motion.endsAt - motion.stopsAt).toBeLessThan(APPROACH_MS + 200)
    }
  })

  it('moves without a jump from the tap to the end, die and camera', () => {
    for (const [sides, seed] of [[6, 3], [20, 8], [4, 12]] as const) {
      const { motion } = throwDie(sides, seed, 1)
      let last = motion.sample(motion.releasedAt - WIND_UP_MS)
      for (let at = motion.releasedAt - WIND_UP_MS + 4; at < motion.endsAt; at += 4) {
        const next = motion.sample(at)
        expect(apart(next.position, last.position), `d${sides} ${at}`).toBeLessThan(0.3)
        expect(quaternionAngleBetween(next.rotation, last.rotation), `d${sides} ${at}`).toBeLessThan(0.4)
        expect(Math.abs(next.view.tilt - last.view.tilt)).toBeLessThan(0.03)
        last = next
      }
    }
  })

  it('is held in one place, turning gently, until the answer is in', () => {
    const { motion } = hold(6, 9)
    for (let at = 500; at < PENDING_AFTER_MS + 2_000; at += 100) {
      const [now, next] = [motion.sample(at), motion.sample(at + 100)]
      expect(apart(now.position, next.position), `${at} ms`).toBeLessThan(0.01)
      expect(quaternionAngleBetween(now.rotation, next.rotation), `${at} ms`).toBeGreaterThan(0.02)
      expect(quaternionAngleBetween(now.rotation, next.rotation), `${at} ms`).toBeLessThan(0.15)
    }
    expect(motion.stopsAt).toBe(Infinity)
  })

  it.each(SIDES)('d%i: every listed throw is still a good one', (sides) => {
    const { solid } = die(sides)
    const numbers = THROW_NUMBERS[sides]
    expect(numbers.length).toBeGreaterThan(30)
    expect(numbers.filter((number) => !isShowThrow(number, solid, sides))).toEqual([])
  })

  it('differs from tap to tap', () => {
    const seedOf = (x: number, entropy: number) => resolveThrowSeed(createDiceLaunchContext(x, 0, entropy))
    expect(seedOf(0.2, 0.5)).toBe(seedOf(0.2, 0.5))
    expect(seedOf(0.2, 0.5)).not.toBe(seedOf(-0.2, 0.5))
    expect(seedOf(0.2, 0.5)).not.toBe(seedOf(0.2, 0.6))
    const [a, b] = [throwDie(6, 5, 3), throwDie(6, 6, 3)].map(({ motion }) => motion.sample(motion.stopsAt).position)
    expect(apart(a, b)).toBeGreaterThan(0.05)
  })
})

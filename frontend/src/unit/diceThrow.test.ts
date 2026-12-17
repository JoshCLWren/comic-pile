/**
 * Issue #7234: one continuous, pointer-seeded physical throw from the current
 * pose to the authoritative winning face. These tests drive the pure motion
 * model directly so the same seed, pointer and response timing always produce
 * the same path, while distinct launches with the same winner diverge.
 */
import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import {
  advanceDiceThrow,
  createDiceThrow,
  getSettledFaceRotation,
  SPIN_DURATION_MS,
  type DiceThrowState,
} from '../components/diceMotion'
import type { DiceLaunchContext } from '../components/diceTypes'
import type { FaceRotation } from '../components/diceProjection'

const FRAME_MS = 16
const START = { x: 0.61, y: -0.24, z: 0.18 }
const TARGET: FaceRotation = { x: -0.37, y: 1.24, z: 0.52 }
const LAUNCH: DiceLaunchContext = { x: 0.45, y: -0.25, seed: 12345 }

interface Run {
  frames: FaceRotation[]
  final: FaceRotation
  settled: boolean
  settledAt: number | null
}

function simulate(
  launch: DiceLaunchContext,
  target: FaceRotation | null,
  targetAtMs: number,
  untilMs = SPIN_DURATION_MS + 64,
  from: FaceRotation = START,
  retarget?: { atMs: number; target: FaceRotation },
): Run {
  let state: DiceThrowState = createDiceThrow(from, launch)
  const frames: FaceRotation[] = []
  for (let now = 0; now <= untilMs; now += FRAME_MS) {
    if (retarget && now >= retarget.atMs) target = retarget.target
    const frame = advanceDiceThrow(state, FRAME_MS, now, now >= targetAtMs ? target : null)
    state = frame.state
    frames.push(frame.rotation)
    if (frame.settled) return { frames, final: frame.rotation, settled: true, settledAt: now }
  }
  return { frames, final: frames.at(-1) ?? from, settled: false, settledAt: null }
}

function orientation(rotation: FaceRotation): THREE.Quaternion {
  return new THREE.Quaternion().setFromEuler(new THREE.Euler(rotation.x, rotation.y, rotation.z))
}

function separation(a: FaceRotation, b: FaceRotation): number {
  return orientation(a).angleTo(orientation(b))
}

function stepSizes(frames: FaceRotation[]): number[] {
  const steps: number[] = []
  for (let i = 1; i < frames.length; i++) steps.push(separation(frames[i - 1], frames[i]))
  return steps
}

describe('pointer-seeded continuous roll throw (#7234)', () => {
  it('reproduces the exact path for equal launch seeds and input points', () => {
    const a = simulate(LAUNCH, TARGET, 96)
    const b = simulate({ ...LAUNCH }, { ...TARGET }, 96)
    expect(a.frames).toEqual(b.frames)
    expect(a.final).toEqual(TARGET)
  })

  it('varies intermediate poses for distinct pointer locations and entropy with the same winner', () => {
    const centre = simulate({ ...LAUNCH, x: 0, y: 0 }, TARGET, 96)
    const left = simulate({ ...LAUNCH, x: -0.85, y: 0.2 }, TARGET, 96)
    const right = simulate({ ...LAUNCH, x: 0.85, y: -0.2 }, TARGET, 96)
    const fresh = simulate({ ...LAUNCH, seed: LAUNCH.seed + 1 }, TARGET, 96)
    const mid = 18
    expect(separation(centre.frames[mid], left.frames[mid])).toBeGreaterThan(0.02)
    expect(separation(centre.frames[mid], right.frames[mid])).toBeGreaterThan(0.02)
    expect(separation(left.frames[mid], right.frames[mid])).toBeGreaterThan(0.02)
    expect(separation(centre.frames[mid], fresh.frames[mid])).toBeGreaterThan(0.02)
    for (const run of [centre, left, right, fresh]) {
      expect(run.settled).toBe(true)
      expect(run.final).toEqual(TARGET)
    }
  })

  it('accelerates and decelerates smoothly for fast, normal and delayed targets', () => {
    for (const targetAtMs of [32, 320, 720]) {
      const run = simulate(LAUNCH, TARGET, targetAtMs)
      expect(run.settled).toBe(true)
      const steps = stepSizes(run.frames)
      expect(Math.max(...steps), `target at ${targetAtMs}ms`).toBeLessThan(0.32)
      // No instantaneous velocity change when the authoritative face arrives:
      // the step immediately after arrival stays close to the one before it.
      const arrival = Math.floor(targetAtMs / FRAME_MS)
      expect(Math.abs(steps[arrival] - steps[arrival - 1])).toBeLessThan(0.06)
      const early = steps.slice(2, 8).reduce((sum, step) => sum + step, 0) / 6
      const late = steps.slice(-8, -2).reduce((sum, step) => sum + step, 0) / 6
      expect(late).toBeLessThan(early)
    }
  })

  it('steers an already moving throw onto a later landing face without restarting', () => {
    const next: FaceRotation = { x: 0.92, y: -0.71, z: 1.1 }
    const run = simulate(LAUNCH, TARGET, 64, SPIN_DURATION_MS + 64, START, { atMs: 480, target: next })
    expect(run.settled).toBe(true)
    expect(run.final).toEqual(next)
    const steps = stepSizes(run.frames)
    expect(Math.max(...steps)).toBeLessThan(0.32)
    // The retarget is a new commanded face in the same draw, not a new throw.
    const switchFrame = Math.floor(480 / FRAME_MS)
    expect(steps[switchFrame]).toBeGreaterThan(0)
    expect(steps[switchFrame]).toBeLessThan(0.2)
  })

  it('settles exactly upright on every supported die', () => {
    for (const sides of [2, 4, 6, 8, 10, 12, 20, 30, 50, 100] as const) {
      for (const face of [1, sides]) {
        const target = getSettledFaceRotation(face, sides, null)
        const run = simulate(LAUNCH, target, 96, SPIN_DURATION_MS + 128, START)
        expect(run.settled, `d${sides} face ${face}`).toBe(true)
        expect(run.final, `d${sides} face ${face}`).toEqual(target)
        expect(Math.max(...stepSizes(run.frames)), `d${sides} face ${face}`).toBeLessThan(0.32)
      }
    }
  })
})

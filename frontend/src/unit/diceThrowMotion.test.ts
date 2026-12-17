/**
 * Issue #7234: the pointer-seeded continuous throw is deterministic (same seed
 * reproduces the path, different seeds diverge), advances in bounded 16ms
 * frames with no pose jumps on all seven production solids, settles upright on
 * the authoritative face, and a d2 always flips forward by at least one full
 * turn before landing.
 */
import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { buildD10Faces } from '../components/d10Geometry'
import {
  SPIN_DURATION_MS,
  createThrowLaunch,
  getContinuousThrowRotation,
  getSettledFaceRotation,
} from '../components/diceMotion'
import { getFaceRotation, type FaceRotation } from '../components/diceProjection'
import type { NumberNormals } from '../components/diceComicAtlas'

const FRAME_MS = 16
const SOLIDS = [2, 4, 6, 8, 10, 12, 20] as const

function orientation(rotation: FaceRotation): THREE.Quaternion {
  return new THREE.Quaternion().setFromEuler(new THREE.Euler(rotation.x, rotation.y, rotation.z))
}

function faceNormals(geometry: THREE.BufferGeometry): THREE.Vector3[] {
  const flat = geometry.index ? geometry.toNonIndexed() : geometry
  const position = flat.getAttribute('position')
  const normals: THREE.Vector3[] = []
  for (let i = 0; i < position.count; i += 3) {
    const [a, b, c] = [i, i + 1, i + 2].map((v) => new THREE.Vector3().fromBufferAttribute(position, v))
    const normal = new THREE.Vector3().crossVectors(b.clone().sub(a), c.clone().sub(a)).normalize()
    if (!normals.some((known) => known.dot(normal) > 0.999)) normals.push(normal)
  }
  return normals
}

function d10Normals(): THREE.Vector3[] {
  return buildD10Faces().faces.map((face) => {
    const [a, b, c, d] = face.map((vertex) => new THREE.Vector3(...vertex))
    const normal = new THREE.Vector3().crossVectors(c.clone().sub(a), d.clone().sub(b)).normalize()
    return normal.dot(a.clone().add(b).add(c).add(d)) < 0 ? normal.negate() : normal
  })
}

function normalsFor(sides: number): NumberNormals | null {
  if (sides === 2) return null
  const geometry =
    sides === 4 ? new THREE.TetrahedronGeometry(1)
    : sides === 6 ? new THREE.BoxGeometry(1, 1, 1)
    : sides === 8 ? new THREE.OctahedronGeometry(1)
    : sides === 10 ? null
    : sides === 12 ? new THREE.DodecahedronGeometry(1)
    : new THREE.IcosahedronGeometry(1)
  const normals = sides === 10 ? d10Normals() : faceNormals(geometry as THREE.BufferGeometry)
  return new Map(normals.map((normal, index) => [index + 1, normal]))
}

/** Deterministic non-trivial starting pose per die. */
function startPose(salt: number): FaceRotation {
  return {
    x: ((salt * 7) % 11) * 0.31 - 1.5,
    y: ((salt * 5) % 9) * 0.47 - 1.8,
    z: ((salt * 3) % 7) * 0.61 - 1.8,
  }
}

interface SampledThrow {
  launch: ReturnType<typeof createThrowLaunch>
  target: FaceRotation
  /** Pose at t=0 plus one pose per 16ms frame, ending exactly at the duration. */
  poses: FaceRotation[]
}

function sampleThrow(seed: number, sides: number, face: number, start: FaceRotation): SampledThrow {
  const launch = createThrowLaunch(seed, 0)
  const target = getSettledFaceRotation(face, sides, normalsFor(sides))
  const poses: FaceRotation[] = []
  for (let t = 0; t < SPIN_DURATION_MS; t += FRAME_MS) {
    poses.push(getContinuousThrowRotation(t, launch, start, target, sides))
  }
  poses.push(getContinuousThrowRotation(SPIN_DURATION_MS, launch, start, target, sides))
  return { launch, target, poses }
}

function stepLengths(poses: FaceRotation[]): number[] {
  const steps: number[] = []
  for (let index = 1; index < poses.length; index += 1) {
    steps.push(orientation(poses[index - 1]).angleTo(orientation(poses[index])))
  }
  return steps
}

describe('seeded continuous throw (#7234)', () => {
  it('reproduces an identical path for one seed and diverges for another', () => {
    const start = { x: 0.4, y: -0.7, z: 0.2 }
    const a = sampleThrow(1234, 6, 4, start)
    const b = sampleThrow(1234, 6, 4, start)
    const c = sampleThrow(5678, 6, 4, start)

    expect(a.launch.angularVelocity).toEqual(b.launch.angularVelocity)
    expect(a.poses).toEqual(b.poses)

    // A different seed takes a visibly different route…
    expect(a.launch.angularVelocity).not.toEqual(c.launch.angularVelocity)
    const diverged = a.poses.some(
      (pose, index) => orientation(pose).angleTo(orientation(c.poses[index])) > 0.05,
    )
    expect(diverged).toBe(true)

    // …and still converges on the same authoritative face.
    const endA = orientation(a.poses.at(-1) as FaceRotation)
    const endC = orientation(c.poses.at(-1) as FaceRotation)
    expect(endA.angleTo(endC)).toBeLessThan(1e-6)
  })

  it('advances in bounded 16ms frames with no pose jumps on every solid', () => {
    for (const sides of SOLIDS) {
      const start = startPose(sides)
      const face = sides === 2 ? 2 : sides - 1
      const { poses } = sampleThrow(sides * 97 + 5, sides, face, start)
      const steps = stepLengths(poses)
      for (const [index, step] of steps.entries()) {
        expect(step, `d${sides} frame ${index + 1}`).toBeLessThan(0.75)
      }
      // The throw visibly travels; it is not a frozen pose.
      expect(steps.reduce((sum, step) => sum + step, 0), `d${sides} path length`).toBeGreaterThan(0.5)
      // The launch accelerates out of rest instead of teleporting on frame one.
      expect(steps[0], `d${sides} first frame`).toBeGreaterThan(0)
    }
  })

  it('settles upright on the authoritative face for all seven solids', () => {
    for (const sides of SOLIDS) {
      for (const face of [1, sides]) {
        const normals = normalsFor(sides)
        const target = getSettledFaceRotation(face, sides, normals)
        const start = startPose(sides + face * 7)
        const launch = createThrowLaunch(sides * 31 + face, 0)

        const end = getContinuousThrowRotation(SPIN_DURATION_MS, launch, start, target, sides)
        expect(
          orientation(end).angleTo(orientation(target)),
          `d${sides} face ${face} settles upright`,
        ).toBeLessThan(1e-6)

        // …after a real traversal, not by starting on the target.
        const mid = getContinuousThrowRotation(SPIN_DURATION_MS / 2, launch, start, target, sides)
        expect(
          orientation(mid).angleTo(orientation(start)),
          `d${sides} face ${face} traverses`,
        ).toBeGreaterThan(0.1)
      }
    }
  })

  it('flips a d2 forward by at least one full turn and lands upright', () => {
    for (const face of [1, 2]) {
      for (const start of [
        { x: 0, y: 0, z: 0 },
        { x: Math.PI, y: 0, z: 0 },
        { x: 0.4, y: 0.3, z: -0.2 },
      ]) {
        const label = `face ${face} from x=${start.x}`
        const target = getSettledFaceRotation(face, 2, null)
        const launch = createThrowLaunch(face * 77 + Math.round(start.x * 100), 0)

        const poses: FaceRotation[] = []
        for (let t = FRAME_MS; t < SPIN_DURATION_MS; t += FRAME_MS) {
          poses.push(getContinuousThrowRotation(t, launch, start, target, 2))
        }
        poses.push(getContinuousThrowRotation(SPIN_DURATION_MS, launch, start, target, 2))

        // Forward-only: the coin never rocks backwards mid-flip.
        const steps = stepLengths([start, ...poses])
        for (const [index, step] of steps.entries()) {
          expect(step, `${label} frame ${index + 1}`).toBeGreaterThan(0)
          expect(step, `${label} frame ${index + 1}`).toBeLessThan(0.75)
        }

        // At least one full forward revolution before the landing.
        const flipped = (poses.at(-1) as FaceRotation).x - start.x
        expect(flipped, label).toBeGreaterThanOrEqual(2 * Math.PI - 1e-3)

        // The eased profile accelerates from rest and decelerates to rest.
        const mid = Math.floor(steps.length / 2)
        expect(steps[0], `${label} starts at rest`).toBeLessThan(steps[mid])
        expect(steps.at(-1) as number, `${label} ends at rest`).toBeLessThan(steps[mid])

        // The final pose is upright modulo whole turns, with y/z eased to target.
        const end = poses.at(-1) as FaceRotation
        const turns = (end.x - target.x) / (2 * Math.PI)
        expect(Math.abs(turns - Math.round(turns)), `${label} whole turns`).toBeLessThan(1e-9)
        expect(end.y, `${label} y settles`).toBeCloseTo(target.y, 9)
        expect(end.z, `${label} z settles`).toBeCloseTo(target.z, 9)
        expect(
          orientation(end).angleTo(orientation(target)),
          `${label} upright`,
        ).toBeLessThan(1e-6)
      }
    }
  })

  it('keeps d2 target selection binary across the flip', () => {
    expect(getSettledFaceRotation(1, 2, null)).toEqual({ x: 0, y: 0, z: 0 })
    expect(getSettledFaceRotation(2, 2, null)).toEqual({ x: Math.PI, y: 0, z: 0 })
    // Stale values from a larger die clamp back to the coin's two faces.
    expect(getSettledFaceRotation(1, 2, null).x).toBe(0)
    const target = getSettledFaceRotation(2, 2, null)
    const launch = createThrowLaunch(5, 0)
    const end = getContinuousThrowRotation(SPIN_DURATION_MS, launch, { x: 0, y: 0, z: 0 }, target, 2)
    expect(orientation(end).angleTo(orientation(target))).toBeLessThan(1e-6)
  })
})

/**
 * Issue #7233: the idle die uses continuous, seeded, clock-driven rigid
 * rotation (no dwell, no upright targets, no fixed repeating tour). It exposes
 * every occupied face over time on all seven production solids, preserves the
 * starting pose, and is frame-rate independent.
 */
import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { buildD10Faces } from '../components/d10Geometry'
import { getIdleRotation, hashIdleSeed } from '../components/diceMotion'
import type { FaceRotation } from '../components/diceProjection'
import { getFocusedFace } from '../components/diceShowcase'

const FRAME_MS = 16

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

const SOLIDS: Array<[number, THREE.Vector3[]]> = [
  [4, [[0, 0, 1], [1, 0, 0], [0, 0, -1], [-1, 0, 0]].map(([x, y, z]) => new THREE.Vector3(x, y, z))],
  [6, faceNormals(new THREE.BoxGeometry(1, 1, 1))],
  [8, faceNormals(new THREE.OctahedronGeometry(1))],
  [10, d10Normals()],
  [12, faceNormals(new THREE.DodecahedronGeometry(1))],
  [20, faceNormals(new THREE.IcosahedronGeometry(1))],
]

const BASES: FaceRotation[] = [
  { x: 0, y: 0, z: 0 },
  { x: Math.PI / 2, y: 0, z: 0 },
  { x: 0.91, y: 1.37, z: 0.53 },
  { x: -2.4, y: 0.2, z: 2.9 },
]

function orientation(rotation: FaceRotation): THREE.Quaternion {
  return new THREE.Quaternion().setFromEuler(new THREE.Euler(rotation.x, rotation.y, rotation.z))
}

function facesShown(sides: number, normals: THREE.Vector3[], base: FaceRotation, seed: number): Set<number> {
  const map = new Map(normals.map((normal, index) => [index + 1, normal]))
  const order = [...map.keys()]
  const shown = new Set<number>()
  for (let t = 0; t <= 36000; t += FRAME_MS) {
    const face = getFocusedFace(order, sides, map, getIdleRotation(t, sides, base, seed))
    if (face != null) shown.add(face)
  }
  return shown
}

describe('idle die rotation (#7233)', () => {
  it('is reproducible for equal seeds and varies across distinct seeds', () => {
    const base = { x: 0.2, y: -0.4, z: 0.1 }
    const a = getIdleRotation(2500, 20, base, 42)
    const b = getIdleRotation(2500, 20, base, 42)
    const c = getIdleRotation(2500, 20, base, 99)
    expect(a).toEqual(b)
    expect(orientation(a).angleTo(orientation(c))).toBeGreaterThan(0.01)
  })

  it('is frame-rate independent (same pose for the same elapsed time)', () => {
    const base = { x: 0.3, y: 0.1, z: -0.2 }
    const seed = 7
    const at2400 = getIdleRotation(2400, 12, base, seed)
    // Sampling at different step sizes must yield the same pose at the same time.
    let stepped: FaceRotation = base
    for (let t = 16; t <= 2400; t += 16) stepped = getIdleRotation(t, 12, base, seed)
    let steppedCoarse: FaceRotation = base
    for (let t = 100; t <= 2400; t += 100) steppedCoarse = getIdleRotation(t, 12, base, seed)
    expect(orientation(stepped).angleTo(orientation(at2400))).toBeLessThan(1e-6)
    expect(orientation(steppedCoarse).angleTo(orientation(at2400))).toBeLessThan(1e-6)
  })

  it('produces continuous bounded rotation with no jumps from frame to frame', () => {
    const base = { x: -0.7, y: 0.5, z: 1.2 }
    for (const sides of [2, 4, 6, 8, 10, 12, 20]) {
      let previous = getIdleRotation(0, sides, base, sides + 11)
      for (let t = FRAME_MS; t <= 4000; t += FRAME_MS) {
        const next = getIdleRotation(t, sides, base, sides + 11)
        const step = orientation(previous).angleTo(orientation(next))
        expect(step).toBeGreaterThan(0)
        expect(step).toBeLessThan(0.06) // slow, never a jump/blur
        previous = next
      }
    }
  })

  it.each(SOLIDS)('exposes every occupied d%i face over time', (sides, normals) => {
    expect(normals).toHaveLength(sides)
    for (const base of BASES) {
      const shown = facesShown(sides, normals, base, sides * 101)
      expect([...shown].sort((a, b) => a - b)).toEqual(Array.from({ length: sides }, (_, i) => i + 1))
    }
  })

  it('flips a d2 continuously so both faces show', () => {
    const start = { x: 0, y: 0, z: 0 }
    const shown = new Set<number>()
    for (let t = 0; t <= 12000; t += FRAME_MS) {
      const face = getFocusedFace([1, 2], 2, null, getIdleRotation(t, 2, start, 3))
      if (face != null) shown.add(face)
    }
    expect([...shown].sort()).toEqual([1, 2])
    // Keeps moving forward (continuous flip), not dwelling.
    const early = getIdleRotation(100, 2, start, 3).x
    const later = getIdleRotation(1000, 2, start, 3).x
    expect(later).toBeGreaterThan(early)
  })

  it('starts from the current pose and moves smoothly from it', () => {
    for (const sides of [2, 6, 20]) {
      for (const base of BASES) {
        expect(orientation(getIdleRotation(0, sides, base, 5)).angleTo(orientation(base))).toBeLessThan(1e-6)
        const turn = orientation(getIdleRotation(FRAME_MS, sides, base, 5)).angleTo(orientation(base))
        expect(turn).toBeGreaterThan(0)
        expect(turn).toBeLessThan(0.06)
      }
    }
  })

  it('derives a stable numeric seed from face-art identity', () => {
    expect(hashIdleSeed('a')).toBe(hashIdleSeed('a'))
    expect(hashIdleSeed('a')).not.toBe(hashIdleSeed('b'))
  })
})

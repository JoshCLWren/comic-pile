/**
 * Issue #6964: the idle die tours every physical face of all seven solids on
 * the renderer clock, a d2 flips end-over-end, and the tour starts from the
 * die's current pose without a jump.
 */
import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { buildD10Faces } from '../components/d10Geometry'
import { getIdleTourRotation, IDLE_TOUR_HALF_PERIOD_MS } from '../components/diceMotion'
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
  [4, faceNormals(new THREE.TetrahedronGeometry(1))],
  [6, faceNormals(new THREE.BoxGeometry(1, 1, 1))],
  [8, faceNormals(new THREE.OctahedronGeometry(1))],
  [10, d10Normals()],
  [12, faceNormals(new THREE.DodecahedronGeometry(1))],
  [20, faceNormals(new THREE.IcosahedronGeometry(1))],
]

const BASES: FaceRotation[] = [
  { x: 0, y: 0, z: 0 },
  { x: Math.PI / 2, y: 0, z: 0 },
  { x: -Math.PI / 2, y: 0, z: 0 },
  { x: 0.91, y: 1.37, z: 0.53 },
  { x: -2.4, y: 0.2, z: 2.9 },
  { x: 3.1, y: -1.1, z: -0.7 },
]

/** The camera axis in the die's own frame: the third row of the XYZ rotation. */
function viewDirection(rotation: FaceRotation): THREE.Vector3 {
  const matrix = new THREE.Matrix4().makeRotationFromEuler(new THREE.Euler(rotation.x, rotation.y, rotation.z))
  const e = matrix.elements
  return new THREE.Vector3(e[2], e[6], e[10])
}

function orientation(rotation: FaceRotation): THREE.Quaternion {
  return new THREE.Quaternion().setFromEuler(new THREE.Euler(rotation.x, rotation.y, rotation.z))
}

function facesShown(sides: number, normals: THREE.Vector3[], base: FaceRotation): Set<number> {
  const map = new Map(normals.map((normal, index) => [index + 1, normal]))
  const order = [...map.keys()]
  const shown = new Set<number>()
  for (let t = 0; t <= IDLE_TOUR_HALF_PERIOD_MS; t += FRAME_MS) {
    const face = getFocusedFace(order, sides, map, getIdleTourRotation(t, sides, base))
    if (face != null) shown.add(face)
  }
  return shown
}

describe('idle die face tour (#6964)', () => {
  it('passes within 30 degrees of every direction, so no face region is skipped', () => {
    const samples = Array.from({ length: 400 }, (_, i) => {
      const y = 1 - (2 * (i + 0.5)) / 400
      const radius = Math.sqrt(1 - y * y)
      const angle = i * Math.PI * (3 - Math.sqrt(5))
      return new THREE.Vector3(Math.cos(angle) * radius, y, Math.sin(angle) * radius)
    })
    for (const base of BASES) {
      const path: THREE.Vector3[] = []
      for (let t = 0; t <= IDLE_TOUR_HALF_PERIOD_MS; t += FRAME_MS) path.push(viewDirection(getIdleTourRotation(t, 6, base)))
      const worst = Math.max(...samples.map((sample) => Math.min(...path.map((point) => sample.angleTo(point)))))
      expect(THREE.MathUtils.radToDeg(worst)).toBeLessThan(30)
    }
  })

  it.each(SOLIDS)('turns every physical d%i face toward the reader within one half period', (sides, normals) => {
    expect(normals).toHaveLength(sides)
    for (const base of BASES) expect(facesShown(sides, normals, base).size).toBe(sides)
  })

  it('shows the cube top and bottom, not only the faces around one axis', () => {
    const normals = faceNormals(new THREE.BoxGeometry(1, 1, 1))
    const top = normals.findIndex((normal) => normal.y > 0.99) + 1
    const bottom = normals.findIndex((normal) => normal.y < -0.99) + 1
    const shown = facesShown(6, normals, BASES[0])
    expect(shown).toContain(top)
    expect(shown).toContain(bottom)
  })

  it('flips a d2 end-over-end so both faces show', () => {
    const start = { x: 0, y: 0, z: 0 }
    expect(getIdleTourRotation(FRAME_MS, 2, start).x).toBeGreaterThan(0)
    const shown = new Set<number>()
    for (let t = 0; t <= IDLE_TOUR_HALF_PERIOD_MS; t += FRAME_MS) {
      const face = getFocusedFace([1, 2], 2, null, getIdleTourRotation(t, 2, start))
      if (face != null) shown.add(face)
    }
    expect([...shown].sort()).toEqual([1, 2])
  })

  it('starts from the current pose and moves smoothly from it', () => {
    for (const sides of [2, 6, 20]) {
      for (const base of BASES) {
        expect(orientation(getIdleTourRotation(0, sides, base)).angleTo(orientation(base))).toBeLessThan(1e-6)
        const turn = orientation(getIdleTourRotation(FRAME_MS, sides, base)).angleTo(orientation(base))
        expect(turn).toBeGreaterThan(0)
        // About 120 degrees a second: brisk, never the old 9 degree crawl or a blur.
        expect(turn).toBeLessThan(0.04)
      }
    }
  })
})

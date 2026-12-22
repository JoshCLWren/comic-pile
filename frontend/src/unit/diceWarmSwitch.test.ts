/**
 * Showcase entry blend used by warm denomination switches (#6965).
 *
 * Real three.js math: the blend starts at the carried pose, moves steadily
 * toward the showcase frame, never collapses to the zero pose, and hands over
 * (null) once WARM_SWITCH_BLEND_MS has run.
 */
import * as THREE from 'three'
import { describe, expect, it, vi } from 'vitest'
import { clampHeroCameraDistance } from '../components/diceGeometryPrimitives'
import { WARM_SWITCH_BLEND_MS, advanceCarriedPose } from '../components/diceShowcase'
import { getSettledFaceRotation } from '../components/diceMotion'
import { createD12Geometry } from '../components/d12Geometry'
import { buildNumberNormals, createComicTextureAtlas } from '../components/diceComicAtlas'
import { getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { cast } from '../utils/cast'

type Pose = { x: number; y: number; z: number }

function angleBetween(a: Pose, b: Pose): number {
  const from = new THREE.Quaternion().setFromEuler(new THREE.Euler(a.x, a.y, a.z))
  const to = new THREE.Quaternion().setFromEuler(new THREE.Euler(b.x, b.y, b.z))
  return from.angleTo(to)
}

describe('advanceCarriedPose (#6965)', () => {
  const carriedFrom: Pose = { x: 1.1, y: 0.6, z: -0.2 }
  const target: Pose = { x: -0.4, y: 0.2, z: 0.9 }

  it('starts at the carried pose and approaches the target monotonically', () => {
    const carry = { from: { ...carriedFrom }, elapsed: 0 }
    const first = advanceCarriedPose(carry, target, 16)
    if (first == null) throw new Error('a 16 ms step must still be blending')
    expect(angleBetween(first, carriedFrom)).toBeLessThan(0.02)
    let remaining = angleBetween(first, target)
    for (let step = 0; step < 20; step += 1) {
      const pose = advanceCarriedPose(carry, target, 16)
      if (pose == null) break
      const next = angleBetween(pose, target)
      expect(next).toBeLessThanOrEqual(remaining + 1e-9)
      expect(Math.hypot(pose.x, pose.y, pose.z)).toBeGreaterThan(0.1)
      remaining = next
    }
  })

  it('hands over once the blend window has run', () => {
    const carry = { from: { ...carriedFrom }, elapsed: 0 }
    expect(advanceCarriedPose(carry, target, WARM_SWITCH_BLEND_MS - 1)).not.toBeNull()
    expect(advanceCarriedPose(carry, target, 1)).toBeNull()
  })

  it('ignores a negative frame delta', () => {
    const carry = { from: { ...carriedFrom }, elapsed: 0 }
    const pose = advanceCarriedPose(carry, target, -500)
    expect(carry.elapsed).toBe(0)
    expect(pose).not.toBeNull()
    expect(angleBetween(pose ?? target, carriedFrom)).toBeLessThan(1e-6)
  })
})

describe('face mapping is per-solid on a warm switch (#6965)', () => {
  it('settles each face from its own solid normals, never a stale mapping', () => {
    // SAFETY: the atlas painter only uses these 2D context operations.
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(cast<CanvasRenderingContext2D>({
      fillRect: vi.fn(), strokeRect: vi.fn(), fillText: vi.fn(),
    }))
    const faceArt = Array.from({ length: 12 }, (_, index) => ({
      face: index + 1,
      issueId: 2000 + index,
      coverUrl: 'data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%2F%3E',
    }))
    const atlas = createComicTextureAtlas(12, getDiceRenderConfigForSides(12), faceArt)
    const normals = buildNumberNormals(createD12Geometry(atlas), atlas.cols, atlas.rows)
    expect(normals.size).toBe(12)
    const faceSix = getSettledFaceRotation(6, 12, normals)
    const faceSeven = getSettledFaceRotation(7, 12, normals)
    expect(angleBetween(faceSix, faceSeven)).toBeGreaterThan(0.1)
    // A cube's face 6 is its back (-Z); the d12 settled pose for face 6 is a
    // different solid's mapping, so the two must not coincide.
    const cubeFaceSix = { x: Math.PI, y: 0, z: 0 }
    expect(angleBetween(cubeFaceSix, faceSix)).toBeGreaterThan(0.1)
  })

  it('keeps the clamp at the bounds every solid stays inside', () => {
    expect(clampHeroCameraDistance(0)).toBe(1.5)
    expect(clampHeroCameraDistance(4)).toBe(4)
    expect(clampHeroCameraDistance(99)).toBe(12)
  })
})

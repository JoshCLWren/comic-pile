/**
 * Showcase entry blend used by warm denomination switches (#6965).
 *
 * Real three.js math: the blend starts at the carried pose, moves steadily
 * toward the showcase frame, never collapses to the zero pose, and hands over
 * (null) once WARM_SWITCH_BLEND_MS has run.
 */
import * as THREE from 'three'
import { describe, expect, it } from 'vitest'
import { WARM_SWITCH_BLEND_MS, advanceCarriedPose } from '../components/diceShowcase'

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

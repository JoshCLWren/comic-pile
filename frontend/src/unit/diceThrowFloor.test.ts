import { BoxGeometry, PerspectiveCamera, Quaternion, Vector3 } from 'three'
import { describe, expect, it } from 'vitest'
import { keepThrowPoseInStage, poseFloorDepth } from '../components/diceThrowFloor'
import { throwContactShadowOpacity } from '../components/diceThrowContactShadow'
import { THROW_CONTACT_PROGRESS, THROW_REBOUND_PROGRESS, throwViewLimit } from '../components/diceThrowSpatial'

const HOME = { x: 0, y: 0, z: 0 }
const CAMERA_Z = 5
const FLAT = { x: 0, y: 0, z: 0, w: 1 }
const corner = new Quaternion().setFromAxisAngle(new Vector3(0, 0, 1), Math.PI / 4)
const CORNER_DOWN = { x: corner.x, y: corner.y, z: corner.z, w: corner.w }

/** Lowest projected vertex of a pose, in normalized device coordinates. */
function lowestProjected(rotation: typeof FLAT, offset: { x: number; y: number; z: number }): number {
  const camera = new PerspectiveCamera(50, 1, 0.1, 100)
  camera.position.set(0, 0, CAMERA_Z)
  camera.updateMatrixWorld(true)
  const geometry = new BoxGeometry(1, 1, 1)
  const points = geometry.getAttribute('position')
  const orientation = new Quaternion(rotation.x, rotation.y, rotation.z, rotation.w)
  const vertex = new Vector3()
  let lowest = Infinity
  for (let i = 0; i < points.count; i++) {
    vertex.set(points.getX(i), points.getY(i), points.getZ(i)).applyQuaternion(orientation).add(new Vector3(offset.x, offset.y, offset.z)).project(camera)
    lowest = Math.min(lowest, vertex.y)
  }
  geometry.dispose()
  return lowest
}

describe('throw floor from the real pose (#7414)', () => {
  it('puts a face-down die on the line where its nearest low corner meets the canvas edge', () => {
    const geometry = new BoxGeometry(1, 1, 1)
    expect(poseFloorDepth(geometry, FLAT, CAMERA_Z, HOME, 0)).toBeCloseTo(throwViewLimit(50) * 4.5 - 0.5, 9)
    geometry.dispose()
  })

  it('gives a corner-down die less room than a face-down die', () => {
    const geometry = new BoxGeometry(1, 1, 1)
    const flat = poseFloorDepth(geometry, FLAT, CAMERA_Z, HOME, 0)
    const pointed = poseFloorDepth(geometry, CORNER_DOWN, CAMERA_Z, HOME, 0)
    expect(pointed).toBeLessThan(flat)
    expect(flat - pointed).toBeCloseTo(Math.SQRT1_2 - 0.5, 6)
    geometry.dispose()
  })

  it('gives no room when the die reaches the camera', () => {
    const geometry = new BoxGeometry(1, 1, 1)
    expect(poseFloorDepth(geometry, FLAT, CAMERA_Z, HOME, CAMERA_Z)).toBe(0)
    geometry.dispose()
  })

  it('lifts a frame that would leave the canvas onto the edge and keeps the rest', () => {
    const geometry = new BoxGeometry(1, 1, 1)
    for (const rotation of [FLAT, CORNER_DOWN]) {
      for (const depth of [-1, 0, 1.2]) {
        const kept = keepThrowPoseInStage({ x: 0.1, y: -10, z: depth }, geometry, rotation, CAMERA_Z, HOME)
        expect(kept.x).toBe(0.1)
        expect(kept.z).toBe(depth)
        expect(lowestProjected(rotation, kept)).toBeCloseTo(-0.98, 6)
        const inside = { x: 0.1, y: kept.y + 0.05, z: depth }
        expect(keepThrowPoseInStage(inside, geometry, rotation, CAMERA_Z, HOME)).toBe(inside)
      }
    }
    geometry.dispose()
  })
})

describe('contact shadow cue (#7414)', () => {
  it('darkens into the strike, holds through it, then fades before rest', () => {
    expect(throwContactShadowOpacity(0)).toBe(0)
    expect(throwContactShadowOpacity(0.12)).toBe(0)
    expect(throwContactShadowOpacity(0.3)).toBeGreaterThan(throwContactShadowOpacity(0.2))
    expect(throwContactShadowOpacity(THROW_CONTACT_PROGRESS)).toBe(1)
    expect(throwContactShadowOpacity(0.5)).toBe(1)
    expect(throwContactShadowOpacity(THROW_REBOUND_PROGRESS)).toBeGreaterThan(0)
    expect(throwContactShadowOpacity(THROW_REBOUND_PROGRESS)).toBeLessThan(1)
    expect(throwContactShadowOpacity(0.9)).toBe(0)
    expect(throwContactShadowOpacity(1)).toBe(0)
  })
})

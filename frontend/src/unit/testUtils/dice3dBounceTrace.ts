import { act, render } from '../../test/renderWithQueryClient'
import { createElement } from 'react'
import { vi } from 'vitest'
import { Quaternion, Vector3 } from 'three'
import { quaternionAngleBetween, quaternionFromEuler, type Quaternion as Rotation } from '../../components/diceThrowMotion'
import type { DiceLaunchContext, DiceSide } from '../../components/diceTypes'
import { resolveHeroCameraDistance } from '../../pages/RollPage/rollStageLayout'
import { ObservedDie as Dice3D, diceMock } from './dice3dHarness'

/** One rendered frame of a throw on the real Three.js camera and mesh. */
export interface BounceFrame {
  at: number
  motion: string | null
  position: { x: number; y: number; z: number }
  rotation: Rotation
  /** Projected vertical extent of the die in normalized device coordinates. */
  bottom: number
  top: number
  /** Projected center of the die in normalized device coordinates. */
  center: number
  shadowVisible: boolean
  shadowOpacity: number
}

export interface BounceTrace {
  frames: BounceFrame[]
  /** Index of the first landing frame (the response frame). */
  landingStart: number
  settledWith: unknown[] | null
}

export const FRAME_MS = 16

/** Projected vertical extent and center of the die, in normalized device coordinates. */
type ProjectedDie = Pick<BounceFrame, 'bottom' | 'top' | 'center'>

function project(): ProjectedDie {
  const mesh = diceMock.lastMesh
  const camera = diceMock.lastCamera
  if (!mesh || !camera) throw new Error('the die must have a mesh and a camera')
  mesh.updateMatrixWorld(true)
  camera.updateMatrixWorld(true)
  camera.updateProjectionMatrix()
  const points = mesh.geometry.getAttribute('position')
  const vertex = new Vector3()
  let bottom = Infinity
  let top = -Infinity
  for (let i = 0; i < points.count; i++) {
    vertex.set(points.getX(i), points.getY(i), points.getZ(i)).applyQuaternion(mesh.quaternion).add(mesh.position).project(camera)
    bottom = Math.min(bottom, vertex.y)
    top = Math.max(top, vertex.y)
  }
  const center = mesh.position.clone().project(camera).y
  return { bottom, top, center }
}

/**
 * Step one authoritative throw on a controlled 16 ms clock (#7414). The
 * response arrives `responseAt` ms after the first frame, and every frame
 * records the mesh pose, its projection and the contact shadow.
 */
export function traceBounce(
  sides: DiceSide,
  launch: DiceLaunchContext,
  responseAt: number,
  face: number,
  reducedMotion = false,
): BounceTrace {
  let nextFrame: FrameRequestCallback | undefined
  vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
    nextFrame = callback
    return 1
  }))
  const tick = (at: number) => act(() => { nextFrame?.(at) })
  const onSettled = vi.fn()
  const cameraDistance = resolveHeroCameraDistance(sides)
  const props = { sides, value: 1, isRolling: true, launch, onSettled, cameraDistance, reducedMotion }
  const view = render(createElement(Dice3D, props))
  const frames: BounceFrame[] = []
  const record = (at: number) => {
    const mesh = diceMock.lastMesh
    if (!mesh) throw new Error('missing mesh')
    const shadow = view.container.querySelector<HTMLElement>('[data-die-contact-shadow]')
    frames.push({
      at,
      motion: view.container.querySelector('.dice-3d')?.getAttribute('data-motion') ?? null,
      position: { x: mesh.position.x, y: mesh.position.y, z: mesh.position.z },
      rotation: quaternionFromEuler({ x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }),
      ...project(),
      shadowVisible: shadow != null && !shadow.hidden,
      shadowOpacity: shadow ? Number(shadow.style.opacity || 0) : 0,
    })
  }
  const start = 1000
  let at = start
  tick(at)
  record(at)
  while (at + FRAME_MS < start + responseAt) {
    at += FRAME_MS
    tick(at)
    record(at)
  }
  view.rerender(createElement(Dice3D, { ...props, spin: { token: 81, face } }))
  at = start + responseAt
  tick(at)
  record(at)
  const landingStart = frames.length - 1
  for (let step = 0; step < 60 && frames[frames.length - 1].motion !== 'settled'; step++) {
    at += FRAME_MS
    tick(at)
    record(at)
  }
  const settledWith = onSettled.mock.calls[0] ?? null
  view.unmount()
  return { frames, landingStart, settledWith }
}

/** Angle turned between two recorded frames, in radians. */
export function turnBetween(a: BounceFrame, b: BounceFrame): number {
  return quaternionAngleBetween(a.rotation, b.rotation)
}

/** Quaternion of an Euler pose, for comparing a settled face. */
export function poseQuaternion(euler: { x: number; y: number; z: number }): Quaternion {
  const q = quaternionFromEuler(euler)
  return new Quaternion(q.x, q.y, q.z, q.w)
}

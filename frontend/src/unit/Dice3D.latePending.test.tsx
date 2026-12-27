/**
 * #7522: a late face. The die is held over the table, turning gently, for the
 * whole wait. Past PENDING_AFTER_MS it reads 'pending', and it is thrown without
 * a snap when the face arrives. Reduced
 * motion stays still throughout. Every case drives a controlled frame clock.
 */
import { act, render } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import {
  quaternionAngleBetween,
  quaternionFromEuler,
} from '../components/diceThrowMotion'
import { PENDING_AFTER_MS } from '../components/diceThrow'
import type { DiceLaunchContext } from '../components/diceTypes'
import { faceHeight, THROW_LIMIT_MS } from './testUtils/dice3dThrowMotionRegression'
import { ObservedDie as Dice3D, diceMock, installDice3DHarness } from './testUtils/dice3dHarness'

installDice3DHarness()

const launch: DiceLaunchContext = { x: 0.2, y: -0.4, seed: 0x12345678 }
const FRAME_MS = 16

function frameDriver() {
  let nextFrame: FrameRequestCallback | undefined
  vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
    nextFrame = callback
    return 1
  }))
  return { tick: (timestamp: number) => act(() => { nextFrame?.(timestamp) }) }
}

function poseQuaternion() {
  const rotation = diceMock.lastMesh?.rotation
  if (!rotation) throw new Error('Missing mesh rotation')
  return quaternionFromEuler({ x: rotation.x, y: rotation.y, z: rotation.z })
}

function position() {
  const at = diceMock.lastMesh?.position
  if (!at) throw new Error('Missing mesh position')
  return { x: at.x, y: at.y, z: at.z }
}

function motionPhase(container: HTMLElement) {
  return container.querySelector('[data-motion]')?.getAttribute('data-motion')
}

/** Angle the die turns in one frame at a given time on the throw clock. */
function frameStepAt(tick: (at: number) => void, at: number) {
  tick(at)
  const before = poseQuaternion()
  tick(at + FRAME_MS)
  return quaternionAngleBetween(before, poseQuaternion())
}

describe('late authoritative face (#7522)', () => {
  it('holds the die, turning gently, and says pending only past the wait limit', () => {
    const frames = frameDriver()
    const { container, rerender } = render(<Dice3D sides={6} value={1} isRolling launch={launch} />)
    const limit = 984 + PENDING_AFTER_MS // The throw clock starts one frame back.
    let held = position()
    for (let at = 1000; at <= limit; at += FRAME_MS) {
      frames.tick(at)
      expect(motionPhase(container)).toBe('tumble')
      if (at > 1600) {
        expect(Math.hypot(position().x - held.x, position().y - held.y, position().z - held.z), `${at} ms`).toBeLessThan(0.01)
      }
      held = position()
    }
    expect(frameStepAt(frames.tick, limit + FRAME_MS)).toBeGreaterThan(0.005)
    expect(frameStepAt(frames.tick, limit + 100)).toBeLessThan(0.05)
    expect(motionPhase(container)).toBe('pending')
    rerender(<Dice3D sides={6} value={1} isRolling launch={{ ...launch, seed: 7 }} />)
    frames.tick(limit + 200)
    frames.tick(limit + 216)
    expect(motionPhase(container)).toBe('tumble')
  })

  it('is thrown from the pending rest when the face arrives, without a snap', () => {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const { container, rerender } = render(
      <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} />,
    )
    for (let at = 1000; at <= 9000; at += FRAME_MS) frames.tick(at)
    expect(motionPhase(container)).toBe('pending')
    const responseAt = 9000
    const preResponse = poseQuaternion()
    rerender(
      <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} spin={{ token: 41, face: 5 }} />,
    )
    frames.tick(responseAt)
    expect(motionPhase(container)).toBe('spin')
    expect(quaternionAngleBetween(preResponse, poseQuaternion())).toBeLessThan(1e-4)

    let settledAt: number | null = null
    let largestStep = 0
    let previous = poseQuaternion()
    for (let at = responseAt + FRAME_MS; at <= responseAt + THROW_LIMIT_MS; at += FRAME_MS) {
      frames.tick(at)
      const current = poseQuaternion()
      largestStep = Math.max(largestStep, quaternionAngleBetween(previous, current))
      previous = current
      if (onSettled.mock.calls.length > 0) {
        settledAt = at
        break
      }
    }
    expect(onSettled).toHaveBeenCalledExactlyOnceWith(41, 5)
    const landingMs = (settledAt ?? Infinity) - responseAt
    expect(landingMs).toBeLessThanOrEqual(THROW_LIMIT_MS)
    expect(largestStep).toBeLessThan(1)
    expect(motionPhase(container)).toBe('settled')
    expect(faceHeight(5, 6)).toBeGreaterThan(0.98)
  })

  it('shows a still pending die at once under reduced motion and snaps to the exact face', () => {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const { container, rerender } = render(
      <Dice3D sides={6} value={1} isRolling reducedMotion launch={launch} onSettled={onSettled} />,
    )
    expect(motionPhase(container)).toBe('pending')
    frames.tick(1000)
    const start = poseQuaternion()
    const home = position()
    for (let at = 1016; at <= 2000; at += FRAME_MS) frames.tick(at)
    expect(motionPhase(container)).toBe('pending')
    expect(quaternionAngleBetween(start, poseQuaternion())).toBe(0)
    expect(position()).toEqual(home)

    rerender(
      <Dice3D sides={6} value={1} isRolling reducedMotion launch={launch} onSettled={onSettled} spin={{ token: 42, face: 3 }} />,
    )
    frames.tick(2016)
    expect(onSettled).toHaveBeenCalledExactlyOnceWith(42, 3)
    expect(motionPhase(container)).toBe('settled')
  })
})

/**
 * #7413: a late authoritative face. The throw keeps its 500 ms budget. After
 * the budget the die coasts to rest and reports a calm 'pending' phase instead
 * of an endless in-place tumble. When the face arrives, it lands promptly from
 * that rest pose without a snap or a restarted throw. Reduced motion shows a
 * still pending die at once. Every case drives a controlled frame clock.
 */
import { act, render } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { SPIN_DURATION_MS } from '../components/diceMotion'
import {
  MIN_THROW_LANDING_MS,
  quaternionAngleBetween,
  quaternionFromEuler,
} from '../components/diceThrowMotion'
import type { DiceLaunchContext } from '../components/diceTypes'
import { ObservedDie as Dice3D, diceMock, expectedFaceRotation, installDice3DHarness } from './testUtils/dice3dHarness'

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

describe('late authoritative face (#7413)', () => {
  it('tumbles inside the budget, then coasts to a calm pending rest at home', () => {
    const frames = frameDriver()
    const { container } = render(<Dice3D sides={6} value={1} isRolling launch={launch} />)
    const home = position()
    // The first frame starts the throw clock one frame back (startedAt = 984).
    frames.tick(1000)
    expect(position()).not.toEqual(home)
    for (let at = 1016; at <= 1400; at += FRAME_MS) frames.tick(at)
    expect(motionPhase(container)).toBe('tumble')
    const inBudgetStep = frameStepAt(frames.tick, 1416)

    // The budget ends at 984 + 500 = 1484. The next frame is pending.
    frames.tick(1480)
    expect(motionPhase(container)).toBe('tumble')
    frames.tick(1496)
    expect(motionPhase(container)).toBe('pending')

    // Without a face the die is still pending and at rest about 1 s later.
    for (let at = 1512; at <= 2600; at += FRAME_MS) frames.tick(at)
    expect(motionPhase(container)).toBe('pending')
    const restingStep = frameStepAt(frames.tick, 2616)
    expect(inBudgetStep).toBeGreaterThan(0.05)
    expect(restingStep).toBeLessThan(inBudgetStep / 100)
    const rest = position()
    expect(rest.x).toBeCloseTo(home.x, 6)
    expect(rest.y).toBeCloseTo(home.y, 6)
    expect(rest.z).toBeCloseTo(home.z, 6)
  })

  it('keeps the 500 ms budget for a prompt face and never shows pending', () => {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const { container, rerender } = render(
      <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} />,
    )
    const phases = new Set<string | null | undefined>()
    for (let at = 1000; at <= 1200; at += FRAME_MS) {
      frames.tick(at)
      phases.add(motionPhase(container))
    }
    rerender(
      <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} spin={{ token: 40, face: 2 }} />,
    )
    let settledAt: number | null = null
    for (let at = 1216; at <= 2000; at += FRAME_MS) {
      frames.tick(at)
      phases.add(motionPhase(container))
      if (onSettled.mock.calls.length > 0) {
        settledAt = at
        break
      }
    }
    expect(onSettled).toHaveBeenCalledExactlyOnceWith(40, 2)
    // The throw clock starts at 984. One frame of tolerance past the budget.
    expect(settledAt ?? Infinity).toBeLessThanOrEqual(984 + SPIN_DURATION_MS + FRAME_MS)
    expect(phases.has('pending')).toBe(false)
  })

  it('lands promptly from the pending rest when the face arrives, without a snap or a restart', () => {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const { container, rerender } = render(
      <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} />,
    )
    for (let at = 1000; at <= 4000; at += FRAME_MS) frames.tick(at)
    expect(motionPhase(container)).toBe('pending')
    const responseAt = 4000
    const preResponse = poseQuaternion()
    rerender(
      <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} spin={{ token: 41, face: 5 }} />,
    )
    frames.tick(responseAt)
    expect(motionPhase(container)).toBe('spin')
    // The rest pose has almost zero speed, so the landing's log map is less
    // exact than in the moving case. 1e-5 rad is far below one pixel.
    expect(quaternionAngleBetween(preResponse, poseQuaternion())).toBeLessThan(1e-5)

    let settledAt: number | null = null
    let largestStep = 0
    let previous = poseQuaternion()
    for (let at = responseAt + FRAME_MS; at <= responseAt + SPIN_DURATION_MS + FRAME_MS; at += FRAME_MS) {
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
    expect(landingMs).toBeGreaterThanOrEqual(MIN_THROW_LANDING_MS)
    expect(landingMs).toBeLessThan(SPIN_DURATION_MS)
    expect(largestStep).toBeLessThan(0.65)
    expect(motionPhase(container)).toBe('settled')
    const target = expectedFaceRotation(5, 6)
    const rotation = diceMock.lastMesh?.rotation
    expect(rotation?.x).toBeCloseTo(target.x, 6)
    expect(rotation?.y).toBeCloseTo(target.y, 6)
    expect(rotation?.z).toBeCloseTo(target.z, 6)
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

import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import Dice3D from '../components/Dice3D'
import { SPIN_DURATION_MS, getSettledFaceRotation } from '../components/diceMotion'
import {
  eulerFromQuaternion,
  quaternionAngleBetween,
  quaternionFromEuler,
} from '../components/diceThrowMotion'
import type { DiceLaunchContext } from '../components/diceTypes'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'
import { diceMock, installDice3DHarness } from './testUtils/dice3dHarness'

vi.mock('three', async () => (await import('./testUtils/dice3dHarness')).createThreeMock())

installDice3DHarness()

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

function frameDriver() {
  let nextFrame: FrameRequestCallback | undefined
  vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
    nextFrame = callback
    return 1
  }))
  return {
    tick: (timestamp: number) => act(() => { nextFrame?.(timestamp) }),
  }
}

function poseQuaternion() {
  const rotation = diceMock.lastMesh?.rotation
  if (!rotation) throw new Error('Missing mesh rotation')
  return quaternionFromEuler({ x: rotation.x, y: rotation.y, z: rotation.z })
}

function pose() {
  const rotation = diceMock.lastMesh?.rotation
  if (!rotation) throw new Error('Missing mesh rotation')
  return { x: rotation.x, y: rotation.y, z: rotation.z }
}

const launchA: DiceLaunchContext = { x: 0.2, y: -0.4, seed: 0x12345678 }
const launchB: DiceLaunchContext = { x: -0.7, y: 0.6, seed: 0x87654321 }

describe('pointer-seeded continuous throw (#7234)', () => {
  it('reproduces the same path for the same launch seed', () => {
    const capture = (launch: DiceLaunchContext) => {
      const frames = frameDriver()
      const { unmount } = render(
        <Dice3D sides={6} value={1} isRolling launch={launch} />,
      )
      const samples: Array<{ x: number; y: number; z: number }> = []
      for (const at of [1000, 1016, 1050, 1120, 1300]) {
        frames.tick(at)
        samples.push(pose())
      }
      unmount()
      return samples
    }
    expect(capture(launchA)).toEqual(capture(launchA))
  })

  it('varies intermediate poses for different pointer/entropy seeds with the same winner', () => {
    const capture = (launch: DiceLaunchContext) => {
      const frames = frameDriver()
      const onSettled = vi.fn()
      const { container, rerender, unmount } = render(
        <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} />,
      )
      frames.tick(1000)
      frames.tick(1016)
      frames.tick(1050)
      rerender(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launch}
          onSettled={onSettled}
          spin={{ token: 5, face: 3 }}
        />,
      )
      frames.tick(1050)
      frames.tick(1200)
      const mid = poseQuaternion()
      for (let at = 1216; at <= 1050 + SPIN_DURATION_MS + 16; at += 16) frames.tick(at)
      expect(onSettled).toHaveBeenCalledExactlyOnceWith(5, 3)
      const target = getSettledFaceRotation(3, 6, null)
      expect(pose()).toEqual(target)
      expect(container.querySelector('.dice-3d')).toHaveAttribute('data-settled-face', '3')
      unmount()
      return mid
    }
    const a = capture(launchA)
    const b = capture(launchB)
    expect(quaternionAngleBetween(a, b)).toBeGreaterThan(0.05)
  })

  it('keeps pose and angular velocity continuous when the response arrives after a delay', () => {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const { rerender, unmount } = render(
      <Dice3D sides={6} value={1} isRolling launch={launchA} onSettled={onSettled} />,
    )
    frames.tick(1000)
    frames.tick(1016)
    frames.tick(1050)
    frames.tick(1200)
    const before = poseQuaternion()
    rerender(
      <Dice3D
        sides={6}
        value={1}
        isRolling
        launch={launchA}
        onSettled={onSettled}
        spin={{ token: 9, face: 5 }}
      />,
    )
    frames.tick(1200)
    expect(quaternionAngleBetween(before, poseQuaternion())).toBeLessThan(1e-6)

    const steps: number[] = []
    let previous = poseQuaternion()
    for (let at = 1216; at <= 1200 + SPIN_DURATION_MS + 16; at += 16) {
      frames.tick(at)
      const current = poseQuaternion()
      steps.push(quaternionAngleBetween(previous, current))
      previous = current
    }
    expect(onSettled).toHaveBeenCalledExactlyOnceWith(9, 5)
    expect(steps[0]).toBeGreaterThan(0)
    expect(Math.max(...steps)).toBeLessThan(0.35)
    expect(steps.at(-2) ?? 0).toBeLessThan(steps[0])
    unmount()
  })

  it('starts immediately on activation and handles a response before the first tumble frame', () => {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const { rerender, unmount } = render(
      <Dice3D sides={6} value={1} isRolling launch={launchA} onSettled={onSettled} />,
    )
    const initial = poseQuaternion()
    frames.tick(1000)
    expect(quaternionAngleBetween(initial, poseQuaternion())).toBeGreaterThan(0)
    unmount()

    const fastFrames = frameDriver()
    const fast = render(
      <Dice3D sides={6} value={1} isRolling launch={launchA} onSettled={onSettled} />,
    )
    const start = poseQuaternion()
    fast.rerender(
      <Dice3D
        sides={6}
        value={1}
        isRolling
        launch={launchA}
        onSettled={onSettled}
        spin={{ token: 11, face: 4 }}
      />,
    )
    fastFrames.tick(1000)
    expect(quaternionAngleBetween(start, poseQuaternion())).toBeLessThan(1e-6)
    fastFrames.tick(1016)
    expect(quaternionAngleBetween(start, poseQuaternion())).toBeGreaterThan(0)
    for (let at = 1032; at <= 1000 + SPIN_DURATION_MS + 16; at += 16) fastFrames.tick(at)
    expect(onSettled).toHaveBeenCalledWith(11, 4)
    fast.unmount()
  })

  it('settles exactly upright on every face of every supported solid', () => {
    for (const sides of [2, 4, 6, 8, 10, 12, 20] as const) {
      for (let face = 1; face <= sides; face++) {
        const frames = frameDriver()
        const onSettled = vi.fn()
        const { unmount } = render(
          <Dice3D
            sides={sides}
            value={1}
            isRolling
            launch={launchA}
            onSettled={onSettled}
            spin={{ token: face, face }}
          />,
        )
        frames.tick(1000)
        for (let at = 1016; at <= 1000 + SPIN_DURATION_MS + 16; at += 16) frames.tick(at)
        expect(onSettled).toHaveBeenCalledExactlyOnceWith(face, face)
        expect(pose()).toEqual(getSettledFaceRotation(face, sides, null))
        unmount()
      }
    }
  })
})

describe('RollDiceButton launch capture (#7234)', () => {
  it('captures normalized local click coordinates and mixes fresh entropy per activation', () => {
    const rect = { left: 100, top: 50, width: 200, height: 100 } as DOMRect
    vi.spyOn(HTMLButtonElement.prototype, 'getBoundingClientRect').mockReturnValue(rect)
    const entropy = vi.spyOn(Math, 'random')
      .mockReturnValueOnce(0.1)
      .mockReturnValueOnce(0.9)
    const onRoll = vi.fn()
    const { getByTestId } = render(
      <RollDiceButton sides={6} value={1} isRolling={false} hasRolled={false} onRoll={onRoll} />,
    )
    const button = getByTestId('main-die-3d')
    fireEvent.click(button, { clientX: 250, clientY: 100 })
    fireEvent.click(button, { clientX: 250, clientY: 100 })
    expect(onRoll).toHaveBeenCalledTimes(2)
    const first = onRoll.mock.calls[0][0] as DiceLaunchContext
    const second = onRoll.mock.calls[1][0] as DiceLaunchContext
    expect(first).toMatchObject({ x: 0.5, y: 0 })
    expect(second).toMatchObject({ x: 0.5, y: 0 })
    expect(first.seed).not.toBe(second.seed)
    expect(entropy).toHaveBeenCalledTimes(2)
  })

  it('uses neutral coordinates with fresh entropy for keyboard activation', () => {
    const entropy = vi.spyOn(Math, 'random')
      .mockReturnValueOnce(0.2)
      .mockReturnValueOnce(0.8)
    const onRoll = vi.fn()
    const { getByTestId } = render(
      <RollDiceButton sides={6} value={1} isRolling={false} hasRolled={false} onRoll={onRoll} />,
    )
    const button = getByTestId('main-die-3d')
    fireEvent.keyDown(button, { key: 'Enter' })
    fireEvent.keyDown(button, { key: ' ' })
    expect(onRoll).toHaveBeenCalledTimes(2)
    const first = onRoll.mock.calls[0][0] as DiceLaunchContext
    const second = onRoll.mock.calls[1][0] as DiceLaunchContext
    expect(first).toMatchObject({ x: 0, y: 0 })
    expect(second).toMatchObject({ x: 0, y: 0 })
    expect(first.seed).not.toBe(second.seed)
    expect(entropy).toHaveBeenCalledTimes(2)
  })

  it('captures touch coordinates when the synthesized click has no point', () => {
    const rect = { left: 0, top: 0, width: 100, height: 100 } as DOMRect
    vi.spyOn(HTMLButtonElement.prototype, 'getBoundingClientRect').mockReturnValue(rect)
    const onRoll = vi.fn()
    const { getByTestId } = render(
      <RollDiceButton sides={6} value={1} isRolling={false} hasRolled={false} onRoll={onRoll} />,
    )
    const button = getByTestId('main-die-3d')
    fireEvent.touchStart(button, { touches: [{ clientX: 75, clientY: 25 }] })
    fireEvent.click(button)
    expect(onRoll).toHaveBeenCalledTimes(1)
    expect(onRoll.mock.calls[0][0]).toMatchObject({ x: 0.5, y: -0.5 })
  })
})

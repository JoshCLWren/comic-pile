/**
 * Issue #7234: the Dice3D throw is seeded by the browser-owned launch context,
 * reproduces the same path for the same seed, and varies intermediate poses for
 * a different pointer/entropy while settling on the same authoritative winner.
 */
import { act, render } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import Dice3D from '../components/Dice3D'
import { SPIN_DURATION_MS, getSettledFaceRotation } from '../components/diceMotion'
import { mixRollLaunchSeed } from '../components/diceTypes'
import { diceMock, installDice3DHarness } from './testUtils/dice3dHarness'

vi.mock('three', async () => (await import('./testUtils/dice3dHarness')).createThreeMock())

installDice3DHarness()

const FRAME_INTERVAL_MS = 16

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('Dice3D pointer-seeded throw (#7234)', () => {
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

  it('reproduces the throw for the same launch and varies the path for the same winner', () => {
    const run = (seed: number) => {
      const frames = frameDriver()
      const onSettled = vi.fn()
      const launch = { pointerX: 0.25, pointerY: 0.75, seed }
      const { container, rerender, unmount } = render(
        <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} />,
      )
      frames.tick(1000)
      frames.tick(1160)
      const tumblePose = container.querySelector('.dice-3d')?.getAttribute('data-die-rotation')
      rerender(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launch}
          onSettled={onSettled}
          spin={{ token: 9, face: 3, issueId: 102, threadId: 902, identityLabel: 'Fixture 3' }}
        />,
      )
      frames.tick(1300)
      const landingPose = container.querySelector('.dice-3d')?.getAttribute('data-die-rotation')
      for (let at = 1300 + FRAME_INTERVAL_MS; at <= 1300 + SPIN_DURATION_MS + FRAME_INTERVAL_MS; at += FRAME_INTERVAL_MS) {
        frames.tick(at)
      }
      const root = container.querySelector('.dice-3d')
      expect(onSettled).toHaveBeenCalledExactlyOnceWith(9, 3)
      const settledFace = root?.getAttribute('data-settled-face')
      const settledRotation = root?.getAttribute('data-die-rotation')
      const target = getSettledFaceRotation(3, 6, null)
      expect(settledRotation).toBe(
        `${target.x.toFixed(4)},${target.y.toFixed(4)},${target.z.toFixed(4)}`,
      )
      unmount()
      return { tumblePose, landingPose, settledFace, settledRotation }
    }
    const seedA = mixRollLaunchSeed(0.2, 0.3, 101)
    const seedB = mixRollLaunchSeed(0.8, 0.4, 101)
    const seedC = mixRollLaunchSeed(0.2, 0.3, 202)
    const first = run(seedA)
    expect(run(seedA)).toEqual(first)
    const pointerVariant = run(seedB)
    const entropyVariant = run(seedC)
    expect(pointerVariant.tumblePose).not.toBe(first.tumblePose)
    expect(entropyVariant.tumblePose).not.toBe(first.tumblePose)
    expect(pointerVariant.settledFace).toBe('3')
    expect(entropyVariant.settledFace).toBe('3')
    expect(pointerVariant.settledRotation).toBe(first.settledRotation)
    expect(entropyVariant.settledRotation).toBe(first.settledRotation)
  })
})

import { act, render } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import Dice3D from '../../components/Dice3D'
import { DiceArtLayer } from '../../components/diceArtLayer'
import { SPIN_DURATION_MS, getSettledFaceRotation } from '../../components/diceMotion'
import {
  MIN_THROW_LANDING_MS,
  quaternionAngleBetween,
  quaternionFromEuler,
} from '../../components/diceThrowMotion'
import type { DiceLaunchContext } from '../../components/diceTypes'
import { diceMock } from './dice3dHarness'

/**
 * Pointer-seeded continuous throw regression (#7234). Registered from
 * Dice3D.test.tsx so the throw suites observe the same shared Three.js double
 * as the component suite without adding a second module mock to a new file.
 */
export function registerDice3DThrowMotionRegression() {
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

  function position() {
    const current = diceMock.lastMesh?.position
    if (!current) throw new Error('Missing mesh position')
    return { x: current.x, y: current.y, z: current.z }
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
      let settledAt: number | null = null
      for (let at = 1216; at <= 1200 + SPIN_DURATION_MS + 16; at += 16) {
        frames.tick(at)
        const current = poseQuaternion()
        steps.push(quaternionAngleBetween(previous, current))
        previous = current
        if (onSettled.mock.calls.length > 0) {
          settledAt = at
          break
        }
      }
      expect(onSettled).toHaveBeenCalledExactlyOnceWith(9, 5)
      expect(settledAt).not.toBeNull()
      // Launch began one frame before the first tick (984); the prompt landing
      // must finish within the 500 ms envelope plus one rendered frame.
      expect(settledAt ?? 0).toBeLessThanOrEqual(984 + SPIN_DURATION_MS + 16)
      expect(steps[0]).toBeGreaterThan(0)
      expect(Math.max(...steps)).toBeLessThan(0.65)
      expect(steps.at(-1) ?? 0).toBeLessThan(steps[0])
      unmount()
    })

    it('starts immediately on activation and handles a response before the first tumble frame', () => {
      const frames = frameDriver()
      const onSettled = vi.fn()
      const { unmount } = render(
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

    it('settles prompt responses at the 500 ms launch deadline within one frame', () => {
      const target = getSettledFaceRotation(4, 6, null)

      // Response available before the first render.
      const beforeFrames = frameDriver()
      const beforeSettled = vi.fn()
      const before = render(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launchA}
          onSettled={beforeSettled}
          spin={{ token: 21, face: 4 }}
        />,
      )
      beforeFrames.tick(1000)
      beforeFrames.tick(1480)
      expect(beforeSettled).not.toHaveBeenCalled()
      beforeFrames.tick(1496)
      expect(beforeSettled).not.toHaveBeenCalled()
      beforeFrames.tick(1512)
      expect(beforeSettled).toHaveBeenCalledExactlyOnceWith(21, 4)
      expect(pose()).toEqual(target)
      before.unmount()

      // Response promptly during motion, 100 ms after launch.
      const promptFrames = frameDriver()
      const promptSettled = vi.fn()
      const prompt = render(
        <Dice3D sides={6} value={1} isRolling launch={launchA} onSettled={promptSettled} />,
      )
      promptFrames.tick(1000)
      prompt.rerender(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launchA}
          onSettled={promptSettled}
          spin={{ token: 22, face: 4 }}
        />,
      )
      promptFrames.tick(1100)
      expect(promptSettled).not.toHaveBeenCalled()
      for (let at = 1116; at <= 1484; at += 16) promptFrames.tick(at)
      expect(promptSettled).toHaveBeenCalledExactlyOnceWith(22, 4)
      expect(pose()).toEqual(target)
      prompt.unmount()

      // Response partway through, 250 ms after launch.
      const partFrames = frameDriver()
      const partSettled = vi.fn()
      const part = render(
        <Dice3D sides={6} value={1} isRolling launch={launchA} onSettled={partSettled} />,
      )
      partFrames.tick(1000)
      part.rerender(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launchA}
          onSettled={partSettled}
          spin={{ token: 23, face: 4 }}
        />,
      )
      partFrames.tick(1250)
      expect(partSettled).not.toHaveBeenCalled()
      partFrames.tick(1474)
      expect(partSettled).not.toHaveBeenCalled()
      partFrames.tick(1490)
      expect(partSettled).toHaveBeenCalledExactlyOnceWith(23, 4)
      expect(pose()).toEqual(target)
      part.unmount()
    })

    it('converges smoothly for a response after the 500 ms deadline without snapping or restarting', () => {
      const frames = frameDriver()
      const onSettled = vi.fn()
      const responseAt = 1600
      const { rerender, unmount } = render(
        <Dice3D sides={6} value={1} isRolling launch={launchA} onSettled={onSettled} />,
      )
      for (let at = 1000; at <= 1600; at += 16) frames.tick(at)
      frames.tick(responseAt)
      const preResponse = poseQuaternion()
      rerender(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launchA}
          onSettled={onSettled}
          spin={{ token: 31, face: 5 }}
        />,
      )
      frames.tick(responseAt)
      expect(quaternionAngleBetween(preResponse, poseQuaternion())).toBeLessThan(1e-6)
      expect(onSettled).not.toHaveBeenCalled()

      const steps: number[] = []
      let previous = poseQuaternion()
      let settledAt: number | null = null
      for (let at = responseAt + 16; at <= responseAt + SPIN_DURATION_MS + 16; at += 16) {
        frames.tick(at)
        const current = poseQuaternion()
        steps.push(quaternionAngleBetween(previous, current))
        previous = current
        if (onSettled.mock.calls.length > 0) {
          settledAt = at
          break
        }
      }
      expect(onSettled).toHaveBeenCalledExactlyOnceWith(31, 5)
      expect(settledAt).not.toBeNull()
      const landingMs = (settledAt ?? 0) - responseAt
      expect(landingMs).toBeGreaterThanOrEqual(MIN_THROW_LANDING_MS)
      expect(landingMs).toBeLessThan(SPIN_DURATION_MS)
      expect(steps.length).toBeGreaterThan(4)
      expect(steps[0]).toBeGreaterThan(0)
      expect(Math.max(...steps)).toBeLessThan(0.65)
      expect(steps.at(-1) ?? 0).toBeLessThan(steps[0])
      expect(pose()).toEqual(getSettledFaceRotation(5, 6, null))
      unmount()
    })

    it('moves the actual mesh laterally, vertically and in depth, then returns to rest', () => {
      const capture = (launch: DiceLaunchContext) => {
        const frames = frameDriver()
        const onSettled = vi.fn()
        const { container, rerender, unmount } = render(
          <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} />,
        )
        frames.tick(1000)
        frames.tick(1016)
        frames.tick(1100)
        rerender(
          <Dice3D
            sides={6}
            value={1}
            isRolling
            launch={launch}
            onSettled={onSettled}
            spin={{ token: 51, face: 4 }}
          />,
        )
        frames.tick(1100)
        const samples: Array<{ at: number; x: number; y: number; z: number }> = []
        for (let at = 1116; at <= 1000 + SPIN_DURATION_MS + 16; at += 16) {
          frames.tick(at)
          samples.push({ at, ...position() })
        }
        expect(onSettled).toHaveBeenCalledExactlyOnceWith(51, 4)
        expect(position()).toEqual({ x: 0, y: 0, z: 0 })
        expect(pose()).toEqual(getSettledFaceRotation(4, 6, null))
        expect(container.querySelector('.dice-3d')).toHaveAttribute('data-die-position', '0.0000,0.0000,0.0000')
        unmount()
        return samples
      }
      const samples = capture(launchA)
      expect(Math.max(...samples.map((p) => Math.abs(p.x)))).toBeGreaterThan(0.001)
      expect(Math.max(...samples.map((p) => Math.abs(p.y)))).toBeGreaterThan(0.001)
      expect(Math.max(...samples.map((p) => p.z))).toBeGreaterThan(0)
      expect(Math.min(...samples.map((p) => p.z))).toBeLessThan(0)
      const other = capture(launchB)
      const mid = samples[Math.floor(samples.length / 3)]
      const midOther = other[Math.floor(other.length / 3)]
      expect(Math.hypot(mid.x - midOther.x, mid.y - midOther.y, mid.z - midOther.z)).toBeGreaterThan(0.001)
    })

    it('keeps mesh position continuous at the response and across every denomination', () => {
      for (const sides of [2, 4, 6, 8, 10, 12, 20] as const) {
        const frames = frameDriver()
        const onSettled = vi.fn()
        const { rerender, unmount } = render(
          <Dice3D sides={sides} value={1} isRolling launch={launchB} onSettled={onSettled} />,
        )
        frames.tick(1000)
        frames.tick(1016)
        frames.tick(1150)
        const before = position()
        rerender(
          <Dice3D
            sides={sides}
            value={1}
            isRolling
            launch={launchB}
            onSettled={onSettled}
            spin={{ token: 61, face: sides }}
          />,
        )
        frames.tick(1150)
        expect(position()).toEqual(before)
        let maxTravel = 0
        for (let at = 1166; at <= 1000 + SPIN_DURATION_MS + 16; at += 16) {
          frames.tick(at)
          maxTravel = Math.max(maxTravel, Math.hypot(position().x, position().y, position().z))
        }
        expect(onSettled).toHaveBeenCalledExactlyOnceWith(61, sides)
        expect(maxTravel).toBeGreaterThan(0)
        expect(position()).toEqual({ x: 0, y: 0, z: 0 })
        expect(pose()).toEqual(getSettledFaceRotation(sides, sides, null))
        unmount()
      }
    })

    it('resets displaced mesh state on reduced motion, cancel and repeated throws', () => {
      const frames = frameDriver()
      const onSettled = vi.fn()
      const first = render(
        <Dice3D sides={6} value={1} isRolling launch={launchA} onSettled={onSettled} />,
      )
      frames.tick(1000)
      frames.tick(1200)
      expect(Math.hypot(position().x, position().y, position().z)).toBeGreaterThan(0.001)
      first.rerender(<Dice3D sides={6} value={1} isRolling={false} launch={launchA} />)
      frames.tick(1216)
      expect(position()).toEqual({ x: 0, y: 0, z: 0 })
      first.unmount()

      const reducedFrames = frameDriver()
      const reduced = render(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launchA}
          reducedMotion
          spin={{ token: 71, face: 3 }}
        />,
      )
      reducedFrames.tick(1000)
      expect(position()).toEqual({ x: 0, y: 0, z: 0 })
      expect(pose()).toEqual(getSettledFaceRotation(3, 6, null))
      reduced.unmount()

      const twiceFrames = frameDriver()
      const secondSettled = vi.fn()
      const twice = render(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launchA}
          onSettled={secondSettled}
          spin={{ token: 72, face: 4 }}
        />,
      )
      twiceFrames.tick(1000)
      for (let at = 1016; at <= 1000 + SPIN_DURATION_MS + 16; at += 16) twiceFrames.tick(at)
      expect(position()).toEqual({ x: 0, y: 0, z: 0 })
      twice.rerender(
        <Dice3D
          sides={6}
          value={4}
          isRolling
          launch={launchB}
          onSettled={secondSettled}
          spin={{ token: 73, face: 2 }}
        />,
      )
      twiceFrames.tick(1600)
      twiceFrames.tick(1800)
      expect(Math.hypot(position().x, position().y, position().z)).toBeGreaterThan(0.001)
      for (let at = 1816; at <= 1600 + SPIN_DURATION_MS + 16; at += 16) twiceFrames.tick(at)
      expect(secondSettled).toHaveBeenLastCalledWith(73, 2)
      expect(position()).toEqual({ x: 0, y: 0, z: 0 })
      twice.unmount()
    })

    it('updates the final rendered pose and art before the settle callback', () => {
      const frames = frameDriver()
      const updateSpy = vi.spyOn(DiceArtLayer.prototype, 'update')
      const target = getSettledFaceRotation(4, 6, null)
      let checkedInsideCallback = false
      const onSettled = vi.fn(() => {
        const mesh = diceMock.lastMesh
        expect(mesh?.rotation.x).toBe(target.x)
        expect(mesh?.rotation.y).toBe(target.y)
        expect(mesh?.rotation.z).toBe(target.z)
        expect(updateSpy).toHaveBeenCalled()
        expect(updateSpy.mock.calls.at(-1)?.[0]).toBe(mesh)
        checkedInsideCallback = true
      })
      const { container, unmount } = render(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launchA}
          onSettled={onSettled}
          spin={{ token: 41, face: 4 }}
        />,
      )
      frames.tick(1000)
      for (let at = 1016; at <= 1000 + SPIN_DURATION_MS + 16; at += 16) frames.tick(at)
      expect(onSettled).toHaveBeenCalledExactlyOnceWith(41, 4)
      expect(checkedInsideCallback).toBe(true)
      expect(container.querySelector('.dice-3d')).toHaveAttribute('data-motion', 'settled')
      unmount()
    })
  })
}
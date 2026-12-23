import { act, render } from '../../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { SPIN_DURATION_MS } from '../../components/diceMotion'
import {
  quaternionAngleBetween,
  quaternionFromEuler,
  type RotationVector,
} from '../../components/diceThrowMotion'
import { buildDieSurface } from '../../components/diceGeometry'
import { getDiceRenderConfigForSides } from '../../components/diceRenderConfig'
import { computeThrowSpatialBounds } from '../../components/diceThrowSpatial'
import type { DiceLaunchContext, DiceSide } from '../../components/diceTypes'
import { ObservedDie as Dice3D, expectedFaceRotation, diceMock } from './dice3dHarness'

function magnitude(v: RotationVector): number {
  return Math.hypot(v.x, v.y, v.z)
}

/**
 * Real depth room for a denomination at the suite's hero camera. The spatial
 * wave amplitude is bounded by this envelope, so depth assertions scale with
 * the actual solid: a d6 nearly fills the camera and has far less room than a
 * d20, while a planar path is still exactly zero.
 */
function depthEnvelope(sides: DiceSide): number {
  const config = getDiceRenderConfigForSides(sides)
  const cols = Math.ceil(Math.sqrt(sides))
  const rows = Math.ceil(sides / cols)
  const { geometry } = buildDieSurface(sides, { ...config, cols, rows })
  geometry.computeBoundingSphere()
  const radius = geometry.boundingSphere?.radius ?? 1
  geometry.dispose()
  const bounds = computeThrowSpatialBounds(radius, 4, 1)
  return Math.min(2 * bounds.zNear, bounds.zFar)
}

/**
 * Spatial throw travel regression (#7364). Registered beside the motion
 * regression from Dice3D.test.tsx so both share the same Three.js double.
 */
export function registerDice3DThrowSpatialRegression() {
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

  function pose() {
    const rotation = diceMock.lastMesh?.rotation
    if (!rotation) throw new Error('Missing mesh rotation')
    return { x: rotation.x, y: rotation.y, z: rotation.z }
  }

  function poseQuaternion() {
    return quaternionFromEuler(pose())
  }

  function position() {
    const current = diceMock.lastMesh?.position
    if (!current) throw new Error('Missing mesh position')
    return { x: current.x, y: current.y, z: current.z }
  }

  const launchA: DiceLaunchContext = { x: 0.2, y: -0.4, seed: 0x12345678 }
  const launchB: DiceLaunchContext = { x: -0.7, y: 0.6, seed: 0x87654321 }

  describe('spatial throw travel (#7364)', () => {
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
        expect(pose()).toEqual(expectedFaceRotation(4, 6))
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
        expect(pose()).toEqual(expectedFaceRotation(sides, sides))
        unmount()
      }
    })

    it('samples deterministic full trajectories with representative target faces for every denomination', () => {
      // The fixture "server" answers 120 ms into the launch envelope, so the
      // landing keeps the remaining budget and settles at the 500 ms deadline.
      const responseAtMs = 120
      const launchAt = 1000
      for (const sides of [2, 4, 6, 8, 10, 12, 20] as const) {
        const faces = sides === 2 ? [1, 2] : [1, sides]
        for (const launch of [launchA, launchB]) {
          for (const face of faces) {
            const frames = frameDriver()
            const onSettled = vi.fn()
            const { rerender, unmount } = render(
              <Dice3D sides={sides} value={1} isRolling launch={launch} onSettled={onSettled} />,
            )
            // The die starts and ends at the same resting position. Sample the
            // whole flight: the pre-response tumble is part of the trajectory.
            expect(position()).toEqual({ x: 0, y: 0, z: 0 })
            frames.tick(launchAt)
            const positions: Array<{ x: number; y: number; z: number }> = [position()]
            frames.tick(launchAt + responseAtMs)
            const beforeResponsePose = poseQuaternion()
            const beforeResponsePosition = position()
            positions.push(beforeResponsePosition)
            rerender(
              <Dice3D
                sides={sides}
                value={1}
                isRolling
                launch={launch}
                onSettled={onSettled}
                spin={{ token: face, face }}
              />,
            )
            frames.tick(launchAt + responseAtMs)
            // Response boundary: the landing continues from the exact pose and
            // spatial offset of the in-flight throw, with no jump or restart.
            expect(quaternionAngleBetween(beforeResponsePose, poseQuaternion())).toBeLessThan(1e-6)
            expect(position()).toEqual(beforeResponsePosition)
            let settledAt: number | null = null
            for (
              let at = launchAt + responseAtMs + 16
              ; at <= launchAt - 16 + SPIN_DURATION_MS + 16
              ; at += 16
            ) {
              frames.tick(at)
              positions.push(position())
              if (onSettled.mock.calls.length > 0) {
                settledAt = at
                break
              }
            }
            expect(onSettled).toHaveBeenCalledExactlyOnceWith(face, face)
            expect(settledAt).not.toBeNull()
            // A prompt response still settles within the 500 ms launch
            // envelope plus one rendered frame, spatial motion included.
            expect(settledAt ?? 0).toBeLessThanOrEqual(launchAt - 16 + SPIN_DURATION_MS + 16)

            // Nontrivial lateral, vertical and depth travel of the physical
            // mesh across the complete flight. The multi-seed sampler in
            // diceThrowSpatial.test.ts pins the toward/away depth structure;
            // this asserts the mesh genuinely travels in depth (a toward
            // lobe plus envelope range), not a constant-z planar path.
            expect(Math.max(...positions.map((p) => Math.abs(p.x)))).toBeGreaterThan(0.005)
            expect(Math.max(...positions.map((p) => Math.abs(p.y)))).toBeGreaterThan(0.005)
            const zs = positions.map((p) => p.z)
            // Scale the depth floor to the real stage envelope. The wave is
            // bounded by it, and a fixed size calibrated against a mocked die
            // radius demanded more depth than the tightest solid (d6) can reach.
            const envelope = depthEnvelope(sides)
            expect(Math.max(...zs)).toBeGreaterThan(envelope * 0.01)
            expect(Math.max(...zs) - Math.min(...zs)).toBeGreaterThan(envelope * 0.02)
            // Damped rebound: the mesh is carried both above and below its home
            // line, and the final approach decelerates far below the peak step.
            const ys = positions.map((p) => p.y)
            const reversals = ys.slice(2).filter(
              (_, i) => (ys[i + 1] - ys[i]) * (ys[i] - ys[i - 1]) < 0,
            ).length
            expect(reversals).toBeGreaterThanOrEqual(1)
            const steps = positions.slice(1).map((p, i) => magnitude({
              x: p.x - positions[i].x,
              y: p.y - positions[i].y,
              z: p.z - positions[i].z,
            }))
            const maxStep = Math.max(...steps)
            expect(maxStep).toBeGreaterThan(0)
            expect(steps.at(-1) ?? Infinity).toBeLessThan(maxStep * 0.5)
            // Final-frame boundary: exact upright winning pose at the rest point.
            expect(pose()).toEqual(expectedFaceRotation(face, sides))
            expect(position()).toEqual({ x: 0, y: 0, z: 0 })
            unmount()
          }
        }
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
      expect(pose()).toEqual(expectedFaceRotation(3, 6))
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
  })
}

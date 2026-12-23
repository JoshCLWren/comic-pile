import { act, render } from '../../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { DiceArtLayer } from '../../components/diceArtLayer'
import { TABLE_DEPTH } from '../../components/diceThrow'
import { rotateVector } from '../../components/diceRollPhysics'
import { quaternionAngleBetween, quaternionConjugate, quaternionFromEuler } from '../../components/diceThrowMotion'
import type { DiceLaunchContext, DiceSide } from '../../components/diceTypes'
import { ObservedDie as Dice3D, expectedFaceRotation, diceMock } from './dice3dHarness'

/** Longest throw after its answer, plus one frame. */
export const THROW_LIMIT_MS = 3_408
const FRAME_MS = 16

/** How far a face points up from the table: 1 when the die lies with it on top. */
export function faceHeight(face: number, sides: DiceSide, art = false): number {
  const rotation = diceMock.lastMesh?.rotation
  if (!rotation) throw new Error('Missing mesh rotation')
  const shown = quaternionFromEuler(expectedFaceRotation(face, sides, art))
  const normal = rotateVector(quaternionConjugate(shown), { x: 0, y: 0, z: 1 })
  return rotateVector(quaternionFromEuler({ x: rotation.x, y: rotation.y, z: rotation.z }), normal).z
}

/** A four-sided die shows its face on the side; the others lie with it on top. */
export const lowestWinner = (sides: DiceSide) => sides === 4 ? 0.2 : 0.98

/**
 * The die component playing a throw (#7234, #7364, #7522). The physics itself
 * is covered by diceThrow.test.ts. Registered from Dice3D.test.tsx so the throw
 * uses the same observable die resources as the component suite.
 */
export function registerDice3DThrowMotionRegression() {
  function frameDriver() {
    let nextFrame: FrameRequestCallback | undefined
    vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
      nextFrame = callback
      return 1
    }))
    const tick = (timestamp: number) => act(() => { nextFrame?.(timestamp) })
    return {
      tick,
      run: (from: number, to: number) => { for (let at = from; at <= to; at += FRAME_MS) tick(at) },
    }
  }

  function mesh() {
    if (!diceMock.lastMesh) throw new Error('Missing mesh')
    return diceMock.lastMesh
  }
  const pose = () => { const { x, y, z } = mesh().rotation; return { x, y, z } }
  const position = () => { const { x, y, z } = mesh().position; return { x, y, z } }
  const orientation = () => quaternionFromEuler(pose())
  const HOME = { x: 0, y: 0, z: 0 }

  const launchA: DiceLaunchContext = { x: 0.2, y: -0.4, seed: 0x12345678 }
  const launchB: DiceLaunchContext = { x: -0.7, y: 0.6, seed: 0x87654321 }

  function start(sides: DiceSide, launch: DiceLaunchContext) {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const element = (face?: number) => (
      <Dice3D sides={sides} value={1} isRolling launch={launch} onSettled={onSettled}
        spin={face ? { token: 100 + face, face } : null} />
    )
    const view = render(element())
    return { ...frames, ...view, onSettled, answer: (face: number) => view.rerender(element(face)) }
  }

  describe('playing a throw (#7522)', () => {
    it('starts on the next frame and drops the die to the table', () => {
      const die = start(6, launchA)
      die.answer(3)
      const before = orientation()
      die.tick(1000)
      expect(quaternionAngleBetween(before, orientation())).toBeGreaterThan(0)
      let lowest = 0
      for (let at = 1016; at <= 1000 + THROW_LIMIT_MS; at += FRAME_MS) {
        die.tick(at)
        lowest = Math.min(lowest, position().z)
      }
      expect(lowest).toBeLessThan(-TABLE_DEPTH * 0.75)
      die.unmount()
    })

    it('goes on from the exact pose when the answer arrives', () => {
      for (const sides of [2, 4, 6, 8, 10, 12, 20] as const) {
        const die = start(sides, launchB)
        die.run(1000, 1304)
        const [turned, placed] = [orientation(), position()]
        die.answer(sides)
        die.tick(1304)
        expect(quaternionAngleBetween(turned, orientation())).toBeLessThan(1e-5)
        expect(Math.hypot(position().x - placed.x, position().y - placed.y, position().z - placed.z)).toBeLessThan(1e-5)
        die.run(1320, 1304 + THROW_LIMIT_MS)
        expect(die.onSettled).toHaveBeenCalledExactlyOnceWith(100 + sides, sides)
        expect(position().z).toBeLessThan(-TABLE_DEPTH + 1.05)
        expect(faceHeight(sides, sides)).toBeGreaterThan(lowestWinner(sides))
        die.unmount()
      }
    })

    it('stops with the winning face up for every face of every supported solid', () => {
      for (const sides of [2, 4, 6, 8, 10, 12, 20] as const) {
        for (let face = 1; face <= sides; face++) {
          const die = start(sides, launchA)
          die.answer(face)
          die.run(1000, 1000 + THROW_LIMIT_MS)
          expect(die.onSettled).toHaveBeenCalledExactlyOnceWith(100 + face, face)
          expect(die.container.querySelector('.dice-3d')).toHaveAttribute('data-settled-face', String(face))
          expect(faceHeight(face, sides), `d${sides} face ${face}`).toBeGreaterThan(lowestWinner(sides))
          die.unmount()
        }
      }
    })

    it('shows the final pose and art before it reports the landing', () => {
      const frames = frameDriver()
      const updateSpy = vi.spyOn(DiceArtLayer.prototype, 'update')
      const onSettled = vi.fn(() => {
        expect(faceHeight(4, 6)).toBeGreaterThan(0.98)
        expect(updateSpy.mock.calls.at(-1)?.[0]).toBe(diceMock.lastMesh)
      })
      const { container, unmount } = render(
        <Dice3D sides={6} value={1} isRolling launch={launchA} onSettled={onSettled} spin={{ token: 41, face: 4 }} />,
      )
      frames.run(1000, 1000 + THROW_LIMIT_MS)
      expect(onSettled).toHaveBeenCalledExactlyOnceWith(41, 4)
      expect(container.querySelector('.dice-3d')).toHaveAttribute('data-motion', 'settled')
      unmount()
    })

    it('puts the die back after a cancel and under reduced motion, and can be thrown twice', () => {
      const frames = frameDriver()
      const cancelled = render(<Dice3D sides={6} value={1} isRolling launch={launchA} />)
      frames.run(1000, 1600)
      expect(position().z).toBeLessThan(-1)
      cancelled.rerender(<Dice3D sides={6} value={1} isRolling={false} launch={launchA} />)
      frames.tick(1616)
      expect(position()).toEqual(HOME)
      cancelled.unmount()

      const stillFrames = frameDriver()
      const still = render(
        <Dice3D sides={6} value={1} isRolling launch={launchA} reducedMotion spin={{ token: 71, face: 3 }} />,
      )
      stillFrames.tick(1000)
      expect(position()).toEqual(HOME)
      expect(pose()).toEqual(expectedFaceRotation(3, 6))
      still.unmount()

      const die = start(6, launchA)
      die.answer(4)
      die.run(1000, 1000 + THROW_LIMIT_MS)
      die.answer(2)
      die.run(5000, 5000 + THROW_LIMIT_MS)
      expect(die.onSettled).toHaveBeenLastCalledWith(102, 2)
      expect(faceHeight(2, 6)).toBeGreaterThan(0.98)
      expect(position().z).toBeLessThan(-TABLE_DEPTH + 1.05)
      die.unmount()
    })
  })
}

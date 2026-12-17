/**
 * Issue #7234: pointer-seeded continuous throw motion.
 *
 * The pre-response tumble is intentionally outside the seeded throw and hands
 * its pose to the arriving spin command without a jump; the throw itself is
 * continuous from the arrival pose, settles exactly on the authoritative face
 * (including the d2's forced full forward turn), and a locked settle notifies
 * completion once per transition rather than once per animation frame.
 */
import { act, render } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import Dice3D from '../components/Dice3D'
import { SPIN_DURATION_MS, getSettledFaceRotation } from '../components/diceMotion'
import { diceMock, installDice3DHarness } from './testUtils/dice3dHarness'

vi.mock('three', async () => (await import('./testUtils/dice3dHarness')).createThreeMock())

installDice3DHarness()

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

// One renderer frame: Dice3D's animate-loop delta fallback is 16ms.
const FRAME_MS = 16

function requireMesh() {
  if (diceMock.lastMesh == null) throw new Error('the mounted die must have a mesh')
  return diceMock.lastMesh
}

function distance(a: { x: number; y: number; z: number }, b: { x: number; y: number; z: number }): number {
  return Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z)
}

it('runs tumble, locked, frozen, target, and idle animation branches', () => {
  const frames = frameDriver()
  const onRollComplete = vi.fn()
  const { container, rerender, unmount } = render(
    <Dice3D sides={6} value={2} isRolling onRollComplete={onRollComplete} />,
  )
  const mesh = requireMesh()
  const root = container.querySelector('.dice-3d')

  // Tumble: isRolling without a spin command advances X strictly every frame
  // and gains Y rotation (the legacy pre-response tumble, #7234).
  expect(root).toHaveAttribute('data-motion', 'tumble')
  frames.tick(1000)
  const tumbleX: number[] = []
  const tumbleY: number[] = []
  for (let frame = 1; frame <= 10; frame += 1) {
    frames.tick(1000 + frame * FRAME_MS)
    tumbleX.push(mesh.rotation.x)
    tumbleY.push(mesh.rotation.y)
  }
  for (let index = 1; index < tumbleX.length; index += 1) {
    expect(tumbleX[index]).toBeGreaterThan(tumbleX[index - 1])
  }
  expect(tumbleY.at(-1)).toBeGreaterThan(0)
  expect(tumbleY.at(-1) as number).toBeGreaterThan(tumbleY[0] as number)
  expect(onRollComplete).not.toHaveBeenCalled()

  // Target: a value change without isRolling eases from the tumble pose to
  // the settled face and reports completion exactly once.
  const preTarget = mesh.rotation.x
  expect(preTarget).toBeGreaterThan(0)
  rerender(<Dice3D sides={6} value={3} onRollComplete={onRollComplete} />)
  for (let frame = 11; frame <= 70 && onRollComplete.mock.calls.length === 0; frame += 1) {
    frames.tick(1000 + frame * FRAME_MS)
  }
  expect(onRollComplete).toHaveBeenCalledTimes(1)
  expect(mesh.rotation.x).toBeLessThan(preTarget)
  expect(mesh.rotation.set).toHaveBeenLastCalledWith(0, 0, 0)
  expect(mesh.rotation.x).toBe(0)

  // Frozen: a freeze re-target holds the pose still across frames.
  rerender(<Dice3D sides={6} value={4} freeze onRollComplete={onRollComplete} />)
  frames.tick(2200)
  expect(onRollComplete).toHaveBeenCalledTimes(2)
  const frozen = { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }
  for (let frame = 0; frame < 20; frame += 1) frames.tick(2216 + frame * FRAME_MS)
  expect(onRollComplete).toHaveBeenCalledTimes(2)
  expect({ x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }).toEqual(frozen)

  // Idle: releasing the freeze lets the presented pose resume idle motion.
  rerender(<Dice3D sides={6} value={5} onRollComplete={onRollComplete} />)
  frames.tick(2600)
  expect(onRollComplete).toHaveBeenCalledTimes(3)
  frames.tick(2616)
  const idleX = mesh.rotation.x
  frames.tick(2632)
  expect(mesh.rotation.x).not.toBe(idleX)

  // Locked: the lock transition snaps to the exact face, reports once, and
  // then holds dead still across every following frame (#7234).
  rerender(<Dice3D sides={6} value={6} lockMotion onRollComplete={onRollComplete} />)
  frames.tick(3000)
  expect(onRollComplete).toHaveBeenCalledTimes(4)
  expect(root).toHaveAttribute('data-motion', 'settled')
  const settleCalls = mesh.rotation.set.mock.calls.length
  const locked = { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }
  for (let frame = 1; frame <= 30; frame += 1) frames.tick(3000 + frame * FRAME_MS)
  expect(onRollComplete).toHaveBeenCalledTimes(4)
  expect(mesh.rotation.set.mock.calls.length).toBe(settleCalls)
  expect({ x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }).toEqual(locked)

  unmount()
  expect(diceMock.geometryDisposals).toBeGreaterThan(0)
  expect(diceMock.materialDisposals).toBeGreaterThan(0)
})

it('notifies roll completion once per lock transition, not once per frame', () => {
  const frames = frameDriver()
  const onRollComplete = vi.fn()
  const { rerender, unmount } = render(
    <Dice3D sides={6} value={3} lockMotion onRollComplete={onRollComplete} />,
  )
  const mesh = requireMesh()

  for (let at = 1000; at <= 1000 + 30 * FRAME_MS; at += FRAME_MS) frames.tick(at)
  expect(onRollComplete).toHaveBeenCalledTimes(1)

  // A new locked value is a new transition: one more notification, still one.
  rerender(<Dice3D sides={6} value={4} lockMotion onRollComplete={onRollComplete} />)
  for (let at = 1600; at <= 1600 + 30 * FRAME_MS; at += FRAME_MS) frames.tick(at)
  expect(onRollComplete).toHaveBeenCalledTimes(2)
  expect(mesh.rotation.x).toBe(0)
  unmount()
})

it('runs the seeded throw from an immediate spin and settles exactly on the target', () => {
  const frames = frameDriver()
  const onSettled = vi.fn()
  const { container, unmount } = render(
    <Dice3D
      sides={6}
      value={1}
      isRolling
      onSettled={onSettled}
      spin={{ token: 5, face: 4, issueId: 4004, threadId: 9, identityLabel: 'Fixture #4' }}
    />,
  )
  const mesh = requireMesh()
  const root = container.querySelector('.dice-3d')
  expect(root).toHaveAttribute('data-motion', 'throw')

  // The throw begins exactly from the arrival pose: no teleport on frame one.
  const arrival = { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }
  frames.tick(1000)
  expect(
    distance({ x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }, arrival),
  ).toBeLessThan(1e-6)

  // Mid-traversal: visibly moving, not settled yet.
  frames.tick(1400)
  expect(onSettled).not.toHaveBeenCalled()
  expect(
    distance({ x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }, arrival),
  ).toBeGreaterThan(0.2)

  for (let at = 1400 + FRAME_MS; at <= 1000 + SPIN_DURATION_MS + FRAME_MS; at += FRAME_MS) {
    frames.tick(at)
  }
  expect(onSettled).toHaveBeenCalledTimes(1)
  expect(onSettled).toHaveBeenCalledWith(5, 4)
  expect(root).toHaveAttribute('data-motion', 'settled')
  expect(root).toHaveAttribute('data-settled-face', '4')

  const target = getSettledFaceRotation(4, 6, null)
  expect(mesh.rotation.set).toHaveBeenLastCalledWith(target.x, target.y, target.z)
  expect(mesh.rotation.x).toBeCloseTo(target.x, 12)
  expect(mesh.rotation.y).toBeCloseTo(target.y, 12)
  expect(mesh.rotation.z).toBeCloseTo(target.z, 12)
  unmount()
})

it('hands the pre-response tumble pose to an arriving spin without a jump', () => {
  const frames = frameDriver()
  const onSettled = vi.fn()
  const { container, rerender, unmount } = render(
    <Dice3D sides={6} value={1} isRolling onSettled={onSettled} />,
  )
  const mesh = requireMesh()

  // The legacy tumble runs while the authoritative offer is awaited; it is
  // deliberately outside the seeded throw and carries no launch seed (#7234).
  frames.tick(1000)
  frames.tick(1016)
  frames.tick(1032)
  const tumble = { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }
  expect(tumble.x).toBeGreaterThan(0)
  expect(tumble.y).toBeGreaterThan(0)
  expect(tumble.z).toBeGreaterThan(0)
  expect(onSettled).not.toHaveBeenCalled()

  // The spin command arrives: the seeded throw starts from the tumble pose.
  rerender(
    <Dice3D
      sides={6}
      value={1}
      isRolling
      onSettled={onSettled}
      spin={{ token: 12, face: 6, issueId: 6006, threadId: 6, identityLabel: 'Fixture #6' }}
    />,
  )
  const root = container.querySelector('.dice-3d')
  expect(root).toHaveAttribute('data-motion', 'throw')
  frames.tick(1048)
  const handoff = { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }
  expect(distance(handoff, tumble)).toBeLessThan(1e-6)
  frames.tick(1064)
  expect(onSettled).not.toHaveBeenCalled()

  for (let at = 1064 + FRAME_MS; at <= 1048 + SPIN_DURATION_MS + FRAME_MS; at += FRAME_MS) {
    frames.tick(at)
  }
  expect(onSettled).toHaveBeenCalledTimes(1)
  expect(onSettled).toHaveBeenCalledWith(12, 6)
  const target = getSettledFaceRotation(6, 6, null)
  expect(mesh.rotation.set).toHaveBeenLastCalledWith(target.x, target.y, target.z)
  unmount()
})

it.each([1, 2])('flips a d2 forward at least one full turn and lands upright on face %i', (face) => {
  const frames = frameDriver()
  const onSettled = vi.fn()
  const { container, unmount } = render(
    <Dice3D
      sides={2}
      value={1}
      isRolling
      onSettled={onSettled}
      spin={{ token: 9 + face, face, issueId: 1000 + face, threadId: 2 }}
    />,
  )
  const mesh = requireMesh()
  const root = container.querySelector('.dice-3d')
  expect(root).toHaveAttribute('data-motion', 'throw')

  // Sample every frame until the authoritative settle snaps the exact pose.
  const samples: number[] = []
  for (
    let at = 1000;
    at <= 1000 + SPIN_DURATION_MS + 2 * FRAME_MS && onSettled.mock.calls.length === 0;
    at += FRAME_MS
  ) {
    frames.tick(at)
    if (onSettled.mock.calls.length === 0) samples.push(mesh.rotation.x)
  }
  expect(onSettled).toHaveBeenCalledTimes(1)
  expect(onSettled).toHaveBeenCalledWith(9 + face, face)

  // Forward-only: the coin never rocks backwards mid-flip.
  for (let index = 1; index < samples.length; index += 1) {
    expect(samples[index]).toBeGreaterThan(samples[index - 1] as number)
  }
  // At least one full forward revolution before landing.
  const flipped = (samples.at(-1) as number) - (samples[0] as number)
  expect(flipped).toBeGreaterThanOrEqual(2 * Math.PI - 1e-3)

  // Upright settlement: the exact authoritative coin pose, not an Euler twin.
  const target = getSettledFaceRotation(face, 2, null)
  expect(mesh.rotation.set).toHaveBeenLastCalledWith(target.x, target.y, target.z)
  expect(mesh.rotation.x).toBe(target.x)
  expect(mesh.rotation.y).toBe(0)
  expect(root).toHaveAttribute('data-motion', 'settled')
  expect(root).toHaveAttribute('data-settled-face', String(face))
  unmount()
})

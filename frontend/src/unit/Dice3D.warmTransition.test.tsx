import { act, render } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { ObservedDie as Dice3D, diceMock, installDice3DHarness } from './testUtils/dice3dHarness'
installDice3DHarness()

/** #6046 owner follow-up: warm denomination switches must not teleport the die. */
describe('Dice3D warm denomination transition (#6046)', () => {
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

  it('carries the presented pose into newly committed geometry and face mapping', () => {
    const frames = frameDriver()
    const { rerender, unmount } = render(<Dice3D sides={6} value={1} />)
    frames.tick(1000)
    const presented = diceMock.lastMesh
    if (presented == null) throw new Error('the mounted die must have a mesh')
    presented.rotation.x = 1.1
    presented.rotation.y = 0.6
    presented.rotation.z = -0.2

    rerender(<Dice3D sides={20} value={1} />)
    const rebuilt = diceMock.lastMesh
    expect(rebuilt).not.toBe(presented)
    expect(rebuilt?.rotation.set).toHaveBeenCalledWith(1.1, 0.6, -0.2)
    unmount()
  })

  it('eases the camera framing on a warm switch and settles on the new distance', () => {
    const frames = frameDriver()
    const { rerender, unmount } = render(<Dice3D sides={6} value={1} cameraDistance={4} />)
    frames.tick(1000)
    const camera = diceMock.lastCamera
    if (camera == null) throw new Error('the mounted die must have a camera')
    expect(camera.position.z).toBeCloseTo(4, 3)

    rerender(<Dice3D sides={20} value={1} cameraDistance={2.75} />)
    frames.tick(1016)
    const eased = camera.position.z
    expect(eased).toBeLessThan(4)
    expect(eased).toBeGreaterThan(2.75)
    for (let at = 1032; at <= 2200; at += 16) frames.tick(at)
    expect(camera.position.z).toBeCloseTo(2.75, 2)
    unmount()
  })

  it('snaps the camera framing to a new denomination under reduced motion', () => {
    const frames = frameDriver()
    const { rerender, unmount } = render(<Dice3D sides={6} value={1} cameraDistance={4} reducedMotion />)
    frames.tick(1000)
    const camera = diceMock.lastCamera
    if (camera == null) throw new Error('the mounted die must have a camera')

    // Reduced motion must not interpolate the framing: the new distance is
    // applied exactly, with no intermediate eased pose.
    rerender(<Dice3D sides={20} value={1} cameraDistance={2.75} reducedMotion />)
    frames.tick(1016)
    expect(camera.position.z).toBeCloseTo(2.75, 6)
    unmount()
  })

  function fixtureArt(sides: number) {
    return Array.from({ length: sides }, (_, index) => ({
      face: index + 1,
      issueId: 100 + index,
      threadId: 900 + index,
      coverUrl: null,
      identityLabel: `Fixture ${index + 1}`,
    }))
  }

  /** Distance between two XYZ Euler poses; these tests keep every pose near one branch, so no wrap-around. */
  function poseStep(a: { x: number; y: number; z: number }, b: { x: number; y: number; z: number }) {
    return Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z)
  }

  it('moves a showcasing die without a snap from a warm switch through the showcase handover (#6965)', () => {
    const frames = frameDriver()
    const onPreviewFace = vi.fn()
    const { container, rerender, unmount } = render(<Dice3D sides={6} value={4} faceArt={fixtureArt(6)} onPreviewFace={onPreviewFace} />)
    for (let at = 1000; at <= 3000; at += 16) frames.tick(at)
    const presented = diceMock.lastMesh
    if (presented == null) throw new Error('the mounted die must have a mesh')
    presented.rotation.x = 1.1
    presented.rotation.y = 0.6
    presented.rotation.z = -0.2

    // d20 with a winning face that is not the showcase's first face: the die
    // settles there from the carried pose, then hands over to the showcase.
    rerender(<Dice3D sides={20} value={7} faceArt={fixtureArt(20)} onPreviewFace={onPreviewFace} />)
    const rebuilt = diceMock.lastMesh
    if (rebuilt == null) throw new Error('the rebuilt die must have a mesh')
    expect(rebuilt).not.toBe(presented)
    let previous = { x: rebuilt.rotation.x, y: rebuilt.rotation.y, z: rebuilt.rotation.z }
    expect(Math.hypot(previous.x, previous.y, previous.z)).toBeGreaterThan(0.5)
    let largestStep = 0
    for (let at = 3016; at <= 7000; at += 16) {
      frames.tick(at)
      const now = { x: rebuilt.rotation.x, y: rebuilt.rotation.y, z: rebuilt.rotation.z }
      largestStep = Math.max(largestStep, poseStep(previous, now))
      previous = now
    }
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-motion', 'idle')
    expect(largestStep).toBeLessThan(0.35)
    unmount()
  })

  it('resumes idle rotation from the presented pose without snapping (#7233)', () => {
    const frames = frameDriver()
    const onPreviewFace = vi.fn()
    const props = { sides: 20 as const, value: 1, faceArt: fixtureArt(20), onPreviewFace }
    const { rerender, unmount } = render(<Dice3D {...props} idlePaused />)
    for (let at = 1000; at <= 2000; at += 16) frames.tick(at)
    const mesh = diceMock.lastMesh
    if (mesh == null) throw new Error('the mounted die must have a mesh')
    const presented = { x: 1.1, y: 0.6, z: -0.2 }
    mesh.rotation.x = presented.x
    mesh.rotation.y = presented.y
    mesh.rotation.z = presented.z

    rerender(<Dice3D {...props} />)
    frames.tick(2016)
    expect(poseStep(presented, mesh.rotation)).toBeLessThan(0.05)
    frames.tick(2032)
    const moved = poseStep(presented, mesh.rotation)
    expect(moved).toBeGreaterThan(0)
    expect(moved).toBeLessThan(0.2)
    unmount()
  })

  it('pause/resume preserves pose and reports the actual visible face (#7233)', () => {
    const frames = frameDriver()
    const onPreviewFace = vi.fn<(face: number | null) => void>()
    const props = { sides: 20 as const, value: 1, faceArt: fixtureArt(20), onPreviewFace }
    const { rerender, unmount } = render(<Dice3D {...props} />)
    for (let at = 1000; at <= 2208; at += 16) frames.tick(at)
    const mesh = diceMock.lastMesh
    if (mesh == null) throw new Error('the mounted die must have a mesh')
    const mid = { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }

    rerender(<Dice3D {...props} idlePaused />)
    frames.tick(2224); frames.tick(3200)
    expect({ x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z }).toEqual(mid)
    const callsDuringPause = onPreviewFace.mock.calls.length
    frames.tick(4200)
    expect(onPreviewFace.mock.calls.length).toBe(callsDuringPause)

    rerender(<Dice3D {...props} />)
    frames.tick(5016)
    expect(poseStep(mid, mesh.rotation)).toBeLessThan(0.05)
    frames.tick(5032)
    expect(poseStep(mid, mesh.rotation)).toBeGreaterThan(0)
    const last = onPreviewFace.mock.calls.at(-1)?.[0]
    expect(last).toBeGreaterThanOrEqual(1)
    expect(last).toBeLessThanOrEqual(20)
    unmount()
  })

  it('keeps the presented pose non-zero on the new solid when it switches (#6965)', () => {
    const frames = frameDriver()
    const { rerender, unmount } = render(<Dice3D sides={6} value={1} />)
    frames.tick(1000)
    const presented = diceMock.lastMesh
    if (presented == null) throw new Error('the mounted die must have a mesh')
    presented.rotation.x = 1.1
    presented.rotation.y = 0.6
    presented.rotation.z = -0.2

    rerender(<Dice3D sides={20} value={7} />)
    const rebuilt = diceMock.lastMesh
    if (rebuilt == null) throw new Error('the rebuilt die must have a mesh')
    expect(rebuilt).not.toBe(presented)
    // The rebuilt d20 starts from the carried pose, never the zero pose.
    expect(Math.hypot(rebuilt.rotation.x, rebuilt.rotation.y, rebuilt.rotation.z)).toBeGreaterThan(0.5)
    expect(rebuilt.rotation.set).toHaveBeenCalledWith(1.1, 0.6, -0.2)
    unmount()
  })

  it('re-targets a rolling die to the new denomination value instead of the old solid target (#6965)', () => {
    const frames = frameDriver()
    const onRollComplete = vi.fn()
    const { rerender, unmount } = render(<Dice3D sides={6} value={6} onRollComplete={onRollComplete} />)
    frames.tick(1000)
    rerender(<Dice3D sides={6} value={6} isRolling onRollComplete={onRollComplete} />)
    frames.tick(1016)

    // Mid-roll denomination switch: the rebuild clears the stale target, and
    // the value effect re-aims at face 7 of the new solid once rolling ends.
    rerender(<Dice3D sides={20} value={7} isRolling onRollComplete={onRollComplete} />)
    rerender(<Dice3D sides={20} value={7} onRollComplete={onRollComplete} />)
    for (let at = 1032; at <= 3000; at += 16) frames.tick(at)
    expect(onRollComplete).toHaveBeenCalled()
    unmount()
  })

  it('exposes the presented showcase face for the browser trajectory recording', () => {
    const frames = frameDriver()
    const onPreviewFace = vi.fn()
    const art = Array.from({ length: 6 }, (_, index) => ({
      face: index + 1,
      issueId: 100 + index,
      threadId: 900 + index,
      coverUrl: null,
      identityLabel: `Fixture ${index + 1}`,
    }))
    const { container, unmount } = render(
      <Dice3D sides={6} value={1} faceArt={art} onPreviewFace={onPreviewFace} />,
    )
    frames.tick(1000)
    const shownFace = Number(container.querySelector('.dice-3d')?.getAttribute('data-showcase-face'))
    expect(shownFace).toBeGreaterThanOrEqual(1)
    expect(shownFace).toBeLessThanOrEqual(6)
    expect(onPreviewFace).toHaveBeenCalledWith(shownFace)
    unmount()
  })
})

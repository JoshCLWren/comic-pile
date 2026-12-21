import { render } from '../../test/renderWithQueryClient'
import { resolveHeroCameraDistance } from '../../pages/RollPage/rollStageLayout'
import { expect, it } from 'vitest'
import { ObservedDie as Dice3D, diceMock } from './dice3dHarness'

export function registerIdleClockRegression(frameDriver: () => { tick: (timestamp: number) => void }) {
  it.each([2, 4, 6, 8, 10, 12, 20] as const)('d%i keeps its idle camera steady over sixty seconds', sides => {
    const frames = frameDriver()
    const distance = resolveHeroCameraDistance(sides)
    const { container, unmount } = render(<Dice3D sides={sides} cameraDistance={distance} />)
    const camera = diceMock.lastCamera
    const mesh = diceMock.lastMesh
    if (!camera || !mesh) throw new Error('Expected the production mesh and camera')
    // The otherwise unconstrained jsdom stage uses the production fallback (200 CSS px).
    const pixelsPerUnit = 200 / (2 * distance * Math.tan(25 * Math.PI / 180))
    const samples: number[] = []
    const rotations = new Set<string>()
    for (let t = 0; t <= 60000; t += 50) {
      camera.updateMatrixWorld(true) // RecordingRenderer does not run WebGLRenderer.render.
      frames.tick(1000 + t)
      if (t >= 1000) {
        samples.push(camera.position.y * pixelsPerUnit)
        rotations.add(container.querySelector('.dice-3d')?.getAttribute('data-die-rotation') ?? '')
      }
    }
    expect(rotations.size).toBeGreaterThan(100)
    expect(Math.max(...samples) - Math.min(...samples)).toBeLessThanOrEqual(0.5)
    unmount()
  })

  it('advances the same idle pose at low refresh and normal refresh rates (#7233)', () => {
    function poseAt(frameCount: number) {
      const frames = frameDriver()
      const { unmount } = render(<Dice3D sides={2} value={1} />)
      frames.tick(1000)
      const mesh = diceMock.lastMesh
      if (mesh == null) throw new Error('the mounted die must have a mesh')
      const initial = mesh.rotation.x
      for (let frame = 1; frame <= frameCount; frame++) {
        frames.tick(1000 + 2400 * frame / frameCount)
      }
      const angle = mesh.rotation.x
      expect(Math.abs(angle - initial)).toBeGreaterThan(0.5)
      unmount()
      return [Math.sin(angle), Math.cos(angle)]
    }

    const normal = poseAt(144) // 60 Hz
    const slow = poseAt(30) // 12.5 Hz
    expect(slow[0]).toBeCloseTo(normal[0], 6)
    expect(slow[1]).toBeCloseTo(normal[1], 6)
  })
}

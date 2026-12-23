import * as THREE from 'three'
import { render } from '../../test/renderWithQueryClient'
import { resolveHeroFov } from '../../pages/RollPage/rollStageLayout'
import { expect, it, vi } from 'vitest'
import { ObservedDie as Dice3D, diceMock } from './dice3dHarness'

export function registerIdleClockRegression(frameDriver: () => { tick: (timestamp: number) => void }) {
  it('does not schedule a rotation loop when matchMedia requests reduced motion', () => {
    vi.stubGlobal('matchMedia', vi.fn(() => ({ matches: true })))
    const frames = frameDriver()
    const { container, rerender, unmount } = render(<Dice3D sides={6} value={3} />)
    const beforePaint = vi.mocked(requestAnimationFrame).mock.calls.length
    frames.tick(64)
    expect(requestAnimationFrame).toHaveBeenCalledTimes(beforePaint)
    const onSettled = vi.fn()
    rerender(<Dice3D sides={6} value={3} spin={{ token: 1, face: 5, issueId: 105, threadId: 5 }} onSettled={onSettled} />)
    frames.tick(80)
    const before = container.querySelector('.dice-face-before')
    expect(before?.querySelector('canvas')).toBeTruthy()
    expect(onSettled).toHaveBeenCalledWith(1, 5)
    before?.dispatchEvent(new Event('animationend'))
    expect(container.querySelector('.dice-face-before')).toBeNull()
    unmount()
  })
  it.each([2, 4, 6, 8, 10, 12, 20] as const)('d%i keeps its idle camera steady over sixty seconds', sides => {
    const frames = frameDriver()
    const fov = resolveHeroFov(sides)
    const { container, unmount } = render(<Dice3D sides={sides} heroFov={fov} />)
    const camera = diceMock.lastCamera
    const mesh = diceMock.lastMesh
    if (!camera || !mesh) throw new Error('Expected the production mesh and camera')
    const projected = new THREE.Vector3()
    const origin = new THREE.Vector3()
    const rotations = new Set<string>()
    const bbox = { xmin: Infinity, xmax: -Infinity, ymin: Infinity, ymax: -Infinity }
    const old = new THREE.PerspectiveCamera(50, 1, 0.1, 1000)
    const oldDistances = { 2: 2.65, 4: 2.6, 6: 3.99, 8: 2.55, 10: 2.7, 12: 2.8, 20: 2.72 }
    old.position.z = oldDistances[sides]
    const maxExtent = { old: 0, now: 0 }
    let maxDrift = 0, arc = 0, scaleRatio = 1
    let previous: THREE.Quaternion | null = null
    const width = 242, height = 182 // measured 390x600 short-phone canvas
    camera.aspect = width / height
    camera.updateProjectionMatrix()
    for (let t = 0; t <= 60000; t += 50) {
      frames.tick(1000 + t)
      camera.updateMatrixWorld(true)
      mesh.updateMatrixWorld(true)
      projected.set(0, 0, 0).applyMatrix4(mesh.matrixWorld).project(camera)
      projected.set(projected.x * width / 2, projected.y * height / 2, 0)
      if (t === 0) origin.copy(projected)
      maxDrift = Math.max(maxDrift, projected.distanceTo(origin))
      rotations.add(container.querySelector('.dice-3d')?.getAttribute('data-die-rotation') ?? '')
      if (previous) arc += previous.angleTo(mesh.quaternion)
      previous = mesh.quaternion.clone()
      const verts = mesh.geometry.getAttribute('position')
      old.position.y = camera.position.y
      old.aspect = camera.aspect
      old.updateProjectionMatrix()
      old.updateMatrixWorld()
      let nearest = Infinity, farthest = 0
      const ranges = [camera, old].map(() => ({ l: Infinity, r: -Infinity, t: -Infinity, b: Infinity }))
      for (let i = 0; i < verts.count; i++) {
        projected.fromBufferAttribute(verts, i).applyMatrix4(mesh.matrixWorld)
        const depth = camera.position.z - projected.z
        nearest = Math.min(nearest, depth); farthest = Math.max(farthest, depth)
        for (const [j, c] of [camera, old].entries()) {
          projected.fromBufferAttribute(verts, i)
          if (c === old && sides === 6) projected.divideScalar(1 / (0.9 * Math.sqrt(3)))
          projected.applyMatrix4(mesh.matrixWorld).project(c)
          const r = ranges[j]
          r.l = Math.min(r.l, projected.x); r.r = Math.max(r.r, projected.x)
          r.b = Math.min(r.b, projected.y); r.t = Math.max(r.t, projected.y)
        }
        projected.set(verts.getX(i), verts.getY(i), verts.getZ(i)).applyMatrix4(mesh.matrixWorld).project(camera)
        bbox.xmin = Math.min(bbox.xmin, projected.x); bbox.xmax = Math.max(bbox.xmax, projected.x)
        bbox.ymin = Math.min(bbox.ymin, projected.y); bbox.ymax = Math.max(bbox.ymax, projected.y)
      }
      scaleRatio = Math.max(scaleRatio, farthest / nearest)
      const extent = (r: typeof ranges[number]) => Math.max((r.r - r.l) * width / 2, (r.t - r.b) * height / 2)
      maxExtent.now = Math.max(maxExtent.now, extent(ranges[0]))
      maxExtent.old = Math.max(maxExtent.old, extent(ranges[1]))
    }
    // The four-sided bar (#7930) is longer than the pyramid it replaced.
    expect(scaleRatio).toBeLessThanOrEqual(sides === 4 ? 1.43 : 1.4)
    if (sides !== 4) expect(Math.abs(maxExtent.now / maxExtent.old - 1), JSON.stringify(maxExtent)).toBeLessThanOrEqual(0.05)
    // A sphere about the pivot bounds every orientation, including poses
    // between samples. Its projected tangent has slope r/sqrt(d²-r²).
    const verts = mesh.geometry.getAttribute('position')
    let radius = 0
    for (let i = 0; i < verts.count; i++) radius = Math.max(radius, Math.hypot(verts.getX(i), verts.getY(i), verts.getZ(i)))
    const depth = camera.position.z - mesh.position.z
    const slope = radius / Math.sqrt(depth ** 2 - radius ** 2)
    const projection = camera.projectionMatrix.elements
    expect(slope * projection[0] + Math.abs(origin.x) * 2 / width).toBeLessThan(1)
    expect(slope * projection[5] + Math.abs(origin.y) * 2 / height).toBeLessThan(1)
    expect(rotations.size).toBeGreaterThan(100)
    expect(maxDrift).toBeLessThanOrEqual(0.5)
    expect(Math.max(bbox.xmax, -bbox.xmin, bbox.ymax, -bbox.ymin)).toBeLessThan(1)
    if (sides !== 2) {
      const degreesPerSecond = arc * 180 / Math.PI / 60
      expect(degreesPerSecond).toBeGreaterThan(35)
      expect(degreesPerSecond).toBeLessThan(45)
    }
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

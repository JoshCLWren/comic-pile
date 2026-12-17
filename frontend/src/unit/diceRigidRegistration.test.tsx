import { act, render } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import Dice3D from '../components/Dice3D'
import { DiceArtLayer } from '../components/diceArtLayer'
import type { FaceFrame } from '../components/diceArtProjection'
import { SPIN_DURATION_MS } from '../components/diceMotion'
import { mixRollLaunchSeed } from '../components/diceTypes'
import { cast } from '../utils/cast'

// Real Three geometry, rotations and matrices; only the GPU is substituted in
// this unit suite. The companion Playwright probe checks actual rendered pixels.
vi.mock('three', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three')>()
  class FakeWebGLRenderer {
    domElement = document.createElement('canvas')
    setSize() {}
    setPixelRatio() {}
    setClearColor() {}
    render() {}
    dispose() {}
  }
  return { ...actual, WebGLRenderer: FakeWebGLRenderer }
})

const RADIUS = 0.9
const CAMERA_Z = 3.99
const VIEWPORT = 640
const FOCAL = VIEWPORT / (2 * Math.tan(25 * Math.PI / 180))
const INSET = 0.93

// Independent d6 reference: face 1 is a square on z=+0.9. The visible
// normal dot view direction changes sign at cos(yaw)=radius/cameraZ.
const frame: FaceFrame = {
  face: 1, center: [0, 0, RADIUS], normal: [0, 0, 1],
  axisU: [1, 0, 0], axisV: [0, 1, 0], radius: RADIUS,
  outline: [[-1, -1], [1, -1], [1, 1], [-1, 1]],
}

function projectX(localX: number, yaw: number): number {
  const worldX = Math.cos(yaw) * localX + Math.sin(yaw) * RADIUS
  const worldZ = -Math.sin(yaw) * localX + Math.cos(yaw) * RADIUS
  return VIEWPORT / 2 + FOCAL * worldX / (CAMERA_Z - worldZ)
}

function artworkWidth(yaw: number): number {
  return Math.abs(projectX(RADIUS * INSET, yaw) - projectX(-RADIUS * INSET, yaw))
}

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

describe('rigid die artwork registration (#6046)', () => {
  it('keeps a resolvable front-facing cover visible until its physical face turns away', async () => {
    const container = document.createElement('div')
    const layer = new DiceArtLayer(container)
    try {
      const ready = layer.setFaces(new Map([[1, frame]]), [{
        face: 1, issueId: 1001, state: 'art',
        coverUrl: 'data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%2F%3E',
      }], 6)
      const image = layer.root.querySelector('img')
      const seam = layer.root.querySelector<HTMLElement>('[data-die-seam="1"]')
      if (!image || !seam) throw new Error('Missing covered face')
      image.dispatchEvent(new Event('load'))
      await ready

      const camera = new THREE.PerspectiveCamera(50, 1, 0.1, 1000)
      camera.position.set(0, 0, CAMERA_Z)
      const mesh = new THREE.Mesh(new THREE.BufferGeometry(), new THREE.MeshStandardMaterial())
      try {
        const angles = [70, 74.625, 74.739, 76, 78]
        const observations = angles.map((degrees) => {
          const yaw = degrees * Math.PI / 180
          mesh.rotation.set(0, yaw, 0)
          layer.update(mesh, camera, VIEWPORT, VIEWPORT)
          return {
            degrees,
            physicallyFacing: CAMERA_Z * Math.cos(yaw) > RADIUS,
            width: artworkWidth(yaw),
            artVisible: image.style.visibility === 'visible',
            seamVisible: seam.style.visibility === 'visible',
          }
        })

        // The two critical poses differ by only 0.114 degrees. Both still
        // expose >10 CSS px of the cover, so a disappearing image is not
        // legitimate perspective or subpixel rasterization.
        expect(observations[1].width).toBeGreaterThan(10)
        expect(observations[2].width).toBeGreaterThan(10)
        expect(observations.map(({ degrees, physicallyFacing, artVisible, seamVisible }) =>
          ({ degrees, physicallyFacing, artVisible, seamVisible }))).toEqual(
          observations.map(({ degrees, physicallyFacing }) =>
            ({ degrees, physicallyFacing, artVisible: physicallyFacing, seamVisible: physicallyFacing })),
        )
      } finally {
        mesh.geometry.dispose()
        mesh.material.dispose()
      }
    } finally {
      layer.dispose()
    }
  })

  it.each([2, 4, 6, 8, 10, 12, 20] as const)('d%i: each cover and seam switches at physical grazing incidence', async (sides) => {
    // Capture the actual atlas/mesh frames, not a square stand-in for each shape.
    // SAFETY: the atlas painter only uses these 2D context operations.
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(cast<CanvasRenderingContext2D>({
      fillRect: vi.fn(), strokeRect: vi.fn(), fillText: vi.fn(),
    }))
    const capture = vi.spyOn(DiceArtLayer.prototype, 'setFaces')
    const faceArt = Array.from({ length: sides }, (_, i) => ({
      face: i + 1, issueId: 1001 + i,
      coverUrl: 'data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%2F%3E',
    }))
    const { unmount } = render(<Dice3D sides={sides} value={1} freeze faceArt={faceArt} />)
    const args = capture.mock.calls.at(-1)
    unmount()
    if (!args) throw new Error('Missing physical frames')
    const [frames] = args
    expect(frames.size).toBe(sides)
    const layer = new DiceArtLayer(document.createElement('div'))
    const camera = new THREE.PerspectiveCamera(50, 1, 0.1, 1000)
    camera.position.set(0, 0, CAMERA_Z)
    const mesh = new THREE.Object3D()
    try {
      const ready = layer.setFaces(...args)
      for (const image of layer.root.querySelectorAll('img')) image.dispatchEvent(new Event('load'))
      await ready
      for (const [face, facet] of frames) {
        const image = layer.root.querySelector<HTMLElement>(`img[data-die-face="${face}"]`)
        const seam = layer.root.querySelector<HTMLElement>(`[data-die-seam="${face}"]`)
        if (!image || !seam) throw new Error(`Missing covered face ${face}`)
        const normal = new THREE.Vector3(...facet.normal).normalize()
        const depth = normal.dot(new THREE.Vector3(...facet.center))
        // A ray to the camera is tangent when cameraZ * cos(tilt) = signed plane depth.
        const tangent = Math.acos(depth / CAMERA_Z)
        // XYZ Euler: yaw into the YZ plane, then pitch to +Z and past the edge.
        const yaw = -Math.atan2(normal.x, normal.z)
        const pitch = Math.atan2(normal.y, Math.hypot(normal.x, normal.z))
        for (const delta of [-0.04, -1e-6, 1e-6, 0.04]) {
          mesh.rotation.set(pitch + tangent + delta, yaw, 0)
          layer.update(mesh, camera, VIEWPORT, VIEWPORT)
          const expected = delta < 0 ? 'visible' : 'hidden'
          expect([image.style.visibility, seam.style.visibility], `face ${face} at tangent + ${delta}`)
            .toEqual([expected, expected])
        }
      }
    } finally {
      layer.dispose()
    }
  })

  it('seeds the continuous throw from launch context and reproduces the same path (#7234)', () => {
    // SAFETY: the atlas painter only uses these 2D context operations.
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(cast<CanvasRenderingContext2D>({
      fillRect: vi.fn(), strokeRect: vi.fn(), fillText: vi.fn(),
    }))
    const command = { token: 9, face: 3, issueId: 102, threadId: 902, identityLabel: 'Fixture 3' }
    const run = (seed: number, immediate = false) => {
      let nextId = 0
      const callbacks = new Map<number, FrameRequestCallback>()
      vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
        callbacks.set(++nextId, callback)
        return nextId
      })
      vi.stubGlobal('cancelAnimationFrame', (id: number) => { callbacks.delete(id) })
      const tick = (timestamp: number) => {
        const batch = [...callbacks.values()]
        callbacks.clear()
        act(() => { batch.forEach((callback) => callback(timestamp)) })
      }
      const onSettled = vi.fn()
      const launch = { pointerX: 0.25, pointerY: 0.75, seed }
      const { container, rerender, unmount } = render(
        <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} spin={immediate ? command : null} />,
      )
      tick(1000)
      tick(immediate ? 1016 : 1160)
      const tumblePose = container.querySelector('.dice-3d')?.getAttribute('data-die-rotation')
      if (!immediate) {
        rerender(
          <Dice3D sides={6} value={1} isRolling launch={launch} onSettled={onSettled} spin={command} />,
        )
      }
      tick(1300)
      const landingPose = container.querySelector('.dice-3d')?.getAttribute('data-die-rotation')
      for (let at = 1300 + 16; at <= 1300 + SPIN_DURATION_MS + 16; at += 16) tick(at)
      const root = container.querySelector('.dice-3d')
      expect(onSettled).toHaveBeenCalledExactlyOnceWith(9, 3)
      const settledFace = root?.getAttribute('data-settled-face')
      const settledRotation = root?.getAttribute('data-die-rotation')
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

    const fastA = run(seedA, true)
    expect(run(seedA, true)).toEqual(fastA)
    const fastB = run(seedB, true)
    expect(fastB.tumblePose).not.toBe(fastA.tumblePose)
    expect(fastB.landingPose).not.toBe(fastA.landingPose)
    expect(fastB.settledRotation).toBe(fastA.settledRotation)
  })

  it('does not retrace the entire authoritative spin backwards when landing on its starting face', () => {
    // SAFETY: the atlas painter only uses these 2D context operations.
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(cast<CanvasRenderingContext2D>({
      fillRect: vi.fn(), strokeRect: vi.fn(), fillText: vi.fn(),
    }))
    let nextId = 0
    const callbacks = new Map<number, FrameRequestCallback>()
    vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
      callbacks.set(++nextId, callback)
      return nextId
    })
    vi.stubGlobal('cancelAnimationFrame', (id: number) => { callbacks.delete(id) })
    const tick = (timestamp: number) => {
      const batch = [...callbacks.values()]
      callbacks.clear()
      act(() => { batch.forEach((callback) => callback(timestamp)) })
    }

    const onSettled = vi.fn()
    const { container, rerender, unmount } = render(<Dice3D sides={6} value={1} freeze />)
    try {
      tick(100)
      rerender(<Dice3D sides={6} value={1} isRolling spin={{ token: 1, face: 1 }} onSettled={onSettled} />)
      tick(1000)
      const fractions = [0.15, 0.25, 0.35, 0.65, 0.75, 0.85]
      const orientations = fractions.map((fraction) => {
        tick(1000 + fraction * SPIN_DURATION_MS)
        const value = container.querySelector('.dice-3d')?.getAttribute('data-die-rotation')
        if (!value) throw new Error('Missing sampled rotation')
        const [x, y, z] = value.split(',').map(Number)
        const [a, b, c] = [Math.cos(x / 2), Math.cos(y / 2), Math.cos(z / 2)]
        const [d, e, f] = [Math.sin(x / 2), Math.sin(y / 2), Math.sin(z / 2)]
        return [d * b * c + a * e * f, a * e * c - d * b * f,
          a * b * f + d * e * c, a * b * c - d * e * f]
      })
      tick(1000 + SPIN_DURATION_MS + 1)
      expect(onSettled).toHaveBeenCalledExactlyOnceWith(1, 1)
      const separation = orientations.slice(0, 3).map((a, index) => {
        const b = orientations[orientations.length - 1 - index]
        const dot = Math.abs(a.reduce((sum, component, i) => sum + component * b[i], 0))
        return 2 * Math.acos(Math.min(1, dot))
      })
      // Quaternions avoid false positives from Euler wrap/gimbal changes.
      // A legitimate roll may revisit one orientation, but not replay all
      // three symmetric poses in reverse order.
      expect(Math.max(...separation), `symmetric pose separations (rad): ${separation.join(', ')}`).toBeGreaterThan(0.1)
    } finally {
      unmount()
    }
  })
})

import { act, render } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import Dice3D from '../components/Dice3D'
import { DiceArtLayer } from '../components/diceArtLayer'
import type { FaceFrame } from '../components/diceArtProjection'
import { SPIN_DURATION_MS } from '../components/diceMotion'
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

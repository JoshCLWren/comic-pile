import { afterEach, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { createD12Geometry } from '../components/d12Geometry'
import { DiceArtLayer, buildFaceFramesForDie } from '../components/diceArtLayer'
import { getArtFaceRotation } from '../components/diceArtProjection'
import { createComicTextureAtlas } from '../components/diceComicAtlas'
import { resolveDiceFaceArt } from '../components/diceFaceArt'
import { getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { cast } from '../utils/cast'

afterEach(() => { vi.restoreAllMocks() })

describe('d12 exterior artwork registration (#6046)', () => {
  it('uses the outside of every pentagon for culling and unmirrored upright artwork', async () => {
    // SAFETY: the atlas painter only uses these 2D context operations.
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(cast<CanvasRenderingContext2D>({
      fillRect: vi.fn(), strokeRect: vi.fn(), fillText: vi.fn(),
    }))
    const faceArt = Array.from({ length: 12 }, (_, i) => ({
      face: i + 1,
      issueId: 1001 + i,
      coverUrl: 'data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%2F%3E',
    }))

    // Drive the exact production pipeline without a WebGL renderer: atlas,
    // geometry and face frames are pure, so the registration assertions run
    // against the real d12 mesh rather than a mocked three.js.
    const atlas = createComicTextureAtlas(12, getDiceRenderConfigForSides(12), faceArt)
    const geometry = createD12Geometry(atlas)
    const frames = buildFaceFramesForDie(geometry, atlas.cols, atlas.rows, 12)
    expect([...frames.keys()].sort((a, b) => a - b)).toEqual(faceArt.map(({ face }) => face))

    // A regular dodecahedron centered at the origin has outward normals
    // parallel to its face centers, independently of triangle winding.
    const layer = new DiceArtLayer(document.createElement('div'))
    const camera = new THREE.PerspectiveCamera(50, 1, 0.1, 1000)
    camera.position.z = 4
    const mesh = new THREE.Object3D()
    const right = new THREE.Vector3(1, 0, 0)
    const up = new THREE.Vector3(0, 1, 0)
    const front = new THREE.Vector3(0, 0, 1)
    try {
      const ready = layer.setFaces(frames, resolveDiceFaceArt(faceArt, 12), 12)
      for (const image of layer.root.querySelectorAll('img')) image.dispatchEvent(new Event('load'))
      await ready
      for (const [face, frame] of frames) {
        const center = new THREE.Vector3(...frame.center)
        const outward = center.clone().normalize()
        const normal = new THREE.Vector3(...frame.normal)
        const u = new THREE.Vector3(...frame.axisU)
        const v = new THREE.Vector3(...frame.axisV)
        expect(center.length(), `face ${face} plane depth`).toBeCloseTo(0.7946545, 5)
        expect(normal.dot(outward), `face ${face} must face outside`).toBeGreaterThan(0.99999)
        expect(u.clone().cross(v).dot(outward), `face ${face} must not mirror artwork`).toBeGreaterThan(0.99999)

        const settled = getArtFaceRotation(frame)
        const rotation = new THREE.Euler(settled.x, settled.y, settled.z)
        expect(outward.clone().applyEuler(rotation).dot(front)).toBeGreaterThan(0.99999)
        expect(u.clone().applyEuler(rotation).dot(right)).toBeGreaterThan(0.99999)
        expect(v.clone().applyEuler(rotation).dot(up)).toBeGreaterThan(0.99999)

        const image = layer.root.querySelector<HTMLElement>(`img[data-die-face="${face}"]`)
        const seam = layer.root.querySelector<HTMLElement>(`[data-die-seam="${face}"]`)
        if (!image || !seam) throw new Error(`Missing artwork for face ${face}`)
        const faceCamera = new THREE.Quaternion().setFromUnitVectors(outward, front)
        const tangent = Math.acos(center.length() / camera.position.z)
        for (const angle of [0, tangent - 0.01, tangent + 0.01, Math.PI]) {
          mesh.quaternion.setFromAxisAngle(up, angle).multiply(faceCamera)
          layer.update(mesh, camera, 640, 640)
          const expected = angle < tangent ? 'visible' : 'hidden'
          expect([image.style.visibility, seam.style.visibility], `face ${face} at ${angle}`)
            .toEqual([expected, expected])
        }
      }
    } finally {
      layer.dispose()
    }
  })
})

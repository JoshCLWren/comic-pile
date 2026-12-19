import { act, render } from '../../test/renderWithQueryClient'
import { afterEach, describe, expect, it, vi } from 'vitest'
import Dice3D from './headlessDie'
import { DiceArtLayer } from '../../components/diceArtLayer'
import type { FaceFrame } from '../../components/diceArtProjection'
import { getSettledFaceRotation } from '../../components/diceMotion'
import { createDiceLaunchContext } from '../../components/diceThrowMotion'
import { cast } from '../../utils/cast'

const CAMERA_Z = 4 // Dice3D default hero camera
const VIEWPORT = 200 // jsdom gives the container no layout size
const FOCAL = VIEWPORT / (2 * Math.tan(25 * Math.PI / 180))
const SEAM_INSET = 0.93

/** A projected point in viewport pixels. */
type ScreenPoint = { x: number; y: number }

/** Three.js XYZ Euler rotation, rightmost factor applied first. */
function rotate(p: readonly number[], rotation: readonly number[]): number[] {
  const [x, y, z] = rotation
  const a = Math.cos(x), b = Math.sin(x)
  const c = Math.cos(y), d = Math.sin(y)
  const e = Math.cos(z), f = Math.sin(z)
  const px = e * p[0] - f * p[1]
  const py = f * p[0] + e * p[1]
  const qx = c * px + d * p[2]
  const qz = -d * px + c * p[2]
  return [qx, a * py - b * qz, b * py + a * qz]
}

/** Independent pinhole projection of a world point, matching the renderer's camera. */
function projectPoint(world: readonly number[]): ScreenPoint {
  const [x, y, z] = world
  return {
    x: VIEWPORT / 2 + FOCAL * x / (CAMERA_Z - z),
    y: VIEWPORT / 2 - FOCAL * y / (CAMERA_Z - z),
  }
}

/** The art box's top-left corner in mesh space, derived from the face outline. */
function artBoxOrigin(frame: FaceFrame): number[] {
  const points = frame.outline.map(([u, v]) => [u * SEAM_INSET, v * SEAM_INSET])
  const left = Math.min(...points.map((p) => p[0]))
  const top = Math.max(...points.map((p) => p[1]))
  return [0, 1, 2].map((i) =>
    frame.center[i]
    + frame.radius * (frame.axisU[i] * left + frame.axisV[i] * top))
}

function distinctCovers(sides: number) {
  return Array.from({ length: sides }, (_, index) => {
    const face = index + 1
    const hue = (face * 47) % 360
    return {
      face,
      issueId: 1000 + face,
      threadId: 9000 + face,
      coverUrl: `data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%3E%3Crect%20width%3D%22400%22%20height%3D%22600%22%20fill%3D%22hsl(${hue}%2C%2068%25%2C%2042%25)%22%2F%3E%3C%2Fsvg%3E`,
      identityLabel: `Settled art fixture #${face}`,
    }
  })
}

function installFrameDriver() {
  let nextId = 0
  const callbacks = new Map<number, FrameRequestCallback>()
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
    callbacks.set(++nextId, callback)
    return nextId
  })
  vi.stubGlobal('cancelAnimationFrame', (id: number) => { callbacks.delete(id) })
  return (timestamp: number) => {
    const batch = [...callbacks.values()]
    callbacks.clear()
    act(() => { batch.forEach((callback) => callback(timestamp)) })
  }
}

/**
 * Settled comic handoff regression (#7364). Registered from Dice3D.art.test.tsx
 * so it shares the existing real-Three (fake WebGL renderer only) double and
 * keeps its real geometry/matrix assertions without adding a new module mock.
 */
export function registerDice3DSettledArtRegression() {
  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  describe('settled comic handoff (#7364)', () => {
    it('announces the target phase while easing to a commanded face (#7364)', () => {
      // SAFETY: the atlas painter only uses these 2D context operations.
      vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(cast<CanvasRenderingContext2D>({
        fillRect: vi.fn(), strokeRect: vi.fn(), fillText: vi.fn(),
      }))
      const tick = installFrameDriver()
      const { container, rerender, unmount } = render(<Dice3D sides={6} value={1} />)
      const root = container.querySelector('.dice-3d')
      if (!root) throw new Error('Missing die container')
      // Face 1 is the identity pose, so the initial mount rests immediately.
      tick(1000)
      expect(root).toHaveAttribute('data-motion', 'idle')
      // A commanded face with a real, non-identity frame eases over many
      // frames: the phase attribute must say 'target' instead of a stale
      // 'idle', so diagnostics and tests never mistake mid-ease for rest.
      rerender(<Dice3D sides={6} value={4} />)
      tick(1016)
      expect(root).toHaveAttribute('data-motion', 'target')
      tick(1032)
      expect(root).toHaveAttribute('data-motion', 'target')
      for (let at = 1048; at <= 1000 + 2400; at += 16) tick(at)
      // The ease completes and the die returns to the idle showcase.
      expect(root).toHaveAttribute('data-motion', 'idle')
      unmount()
    })
    it('presents the selected comic as the final visible frame before the settle handoff, then throws again', async () => {
      // SAFETY: the atlas painter only uses these 2D context operations.
      vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(cast<CanvasRenderingContext2D>({
        fillRect: vi.fn(), strokeRect: vi.fn(), fillText: vi.fn(),
      }))
      const tick = installFrameDriver()

      const capture = vi.spyOn(DiceArtLayer.prototype, 'setFaces')
      const settled: Array<{ token: number; face: number }> = []
      const onSettled = (token: number, face: number) => { settled.push({ token, face }) }
      const launch = createDiceLaunchContext(0, 0, 0.5)
      const { container, rerender, unmount } = render(
        <Dice3D
          sides={6}
          value={1}
          isRolling
          launch={launch}
          faceArt={distinctCovers(6)}
          spin={{ token: 1, face: 4, issueId: 1004, threadId: 9004, identityLabel: 'Fixture #4' }}
          onSettled={onSettled}
        />,
      )

      const frames = capture.mock.calls.at(-1)?.[0]
      // SAFETY: `capture` mocks DiceArtLayer, whose last call returns the art-layer ready promise.
      const ready = capture.mock.results.at(-1)?.value as Promise<void> | undefined
      if (!frames || !ready) throw new Error('Missing art layer face set')
      for (const image of container.querySelectorAll('.dice-art-layer img')) {
        image.dispatchEvent(new Event('load'))
      }
      await act(async () => { await ready })

      // The authoritative throw lands on face 4 within the 500 ms envelope.
      tick(1000)
      for (let at = 1016; at <= 1000 + 500 + 16; at += 16) tick(at)
      expect(settled).toEqual([{ token: 1, face: 4 }])

      const root = container.querySelector('.dice-3d')
      if (!root) throw new Error('Missing die container')
      expect(root).toHaveAttribute('data-motion', 'settled')
      expect(root).toHaveAttribute('data-settled-face', '4')
      expect(root).toHaveAttribute('data-die-position', '0.0000,0.0000,0.0000')

      // The final visible frame is the selected comic: exactly one cover is
      // visible, it is face 4, and its projection is the settled pose of the
      // same physical mesh that carries the geometry.
      const visible = [...container.querySelectorAll<HTMLElement>('.dice-art-layer img')]
        .filter((image) => image.style.visibility === 'visible')
      expect(visible).toHaveLength(1)
      const winner = visible[0]
      expect(winner.dataset.dieFace).toBe('4')
      expect(winner.dataset.state).toBe('loaded')

      const rotation = (root.getAttribute('data-die-rotation') ?? '').split(',').map(Number)
      expect(rotation).toHaveLength(3)
      const frame4 = frames.get(4)
      if (!frame4) throw new Error('Missing face 4 frame')
      // The winning face physically faces the reader when settled.
      const worldNormal = rotate(frame4.normal, rotation)
      expect(worldNormal[2]).toBeGreaterThan(0.999)
      // The mesh is at rest, so the art box origin projects from the local pose.
      const expectedOrigin = projectPoint(rotate(artBoxOrigin(frame4), rotation))
      const matrixValues = (winner.style.transform.slice(9, -1)).split(',').map(Number)
      expect(Math.abs(matrixValues[12] / matrixValues[15] - expectedOrigin.x)).toBeLessThan(1e-3)
      expect(Math.abs(matrixValues[13] / matrixValues[15] - expectedOrigin.y)).toBeLessThan(1e-3)
      // The presented pose is the exact authoritative face rotation (the attribute
      // is rounded to 4 decimals, so compare with the matching tolerance).
      const settledRotation = getSettledFaceRotation(4, 6, null, frames)
      rotation.forEach((value, index) => {
        expect(Math.abs(value - [settledRotation.x, settledRotation.y, settledRotation.z][index]))
          .toBeLessThan(5e-5)
      })

      // A subsequent throw works: the next token settles on its exact face and
      // the previously presented comic is no longer the visible frame.
      rerender(
        <Dice3D
          sides={6}
          value={2}
          isRolling
          launch={launch}
          faceArt={distinctCovers(6)}
          spin={{ token: 2, face: 2, issueId: 1002, threadId: 9002, identityLabel: 'Fixture #2' }}
          onSettled={onSettled}
        />,
      )
      for (let at = 1532; at <= 1532 + 500 + 32; at += 16) tick(at)
      expect(settled).toEqual([{ token: 1, face: 4 }, { token: 2, face: 2 }])
      expect(root).toHaveAttribute('data-settled-face', '2')
      expect(root).toHaveAttribute('data-die-position', '0.0000,0.0000,0.0000')
      const afterSecond = [...container.querySelectorAll<HTMLElement>('.dice-art-layer img')]
        .filter((image) => image.style.visibility === 'visible')
      expect(afterSecond).toHaveLength(1)
      expect(afterSecond[0].dataset.dieFace).toBe('2')
      unmount()
    })
  })
}

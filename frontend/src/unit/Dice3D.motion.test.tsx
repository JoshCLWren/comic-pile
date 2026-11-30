import { act, render } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import Dice3D, {
  getSettledFaceRotation,
  IDLE_Y_RADIANS_PER_MS,
  SPIN_DURATION_MS,
} from '../components/Dice3D'
import { cast } from '../utils/cast'

/**
 * Renderer-time dice motion and settled-face lifecycle (#6046). Split from
 * the main renderer suite for the file-size ratchet; assertions are verbatim.
 */
// Cover textures in these focused tests never need real bytes; the shared
// client is stubbed with a minimal thenable so proxy loading stays inert.
vi.mock('../services/httpClient', () => ({
  defaultHttpClient: () => ({
    get: () => ({ then: () => ({ catch: () => undefined }) }),
  }),
}))

const diceMock = vi.hoisted(() => ({
  failRenderer: false,
  noIndex: false,
  emptyBox: false,
  noMap: false,
  noGeometry: false,
  noMaterial: false,
  throwBox: false,
  // SAFETY: prefixed mesh slot stays null until a Mesh is constructed, so the union is only read post-assignment.
  lastMesh: null as { rotation: { x: number; y: number; z: number; set: ReturnType<typeof vi.fn> } } | null,
}))

vi.mock('three', () => {
  class BufferGeometry {
    attributes: Record<
      string,
      {
        count?: number
        getX: (idx: number) => number
        getY?: (idx: number) => number
        getZ?: (idx: number) => number
      }
    >
    index: { count: number; getX: (idx: number) => number }

    constructor() {
      this.attributes = {
        position: {
          count: 3,
          getX: () => 0,
          getY: () => 0,
          getZ: () => 0,
        },
        uv: {
          getX: () => 0.1,
          getY: () => 0.1,
        },
      }
      this.index = {
        count: 3,
        getX: (idx: number) => idx,
      }
    }
    getAttribute(name: string) {
      return this.attributes[name]
    }
    getIndex() {
      return diceMock.noIndex ? null : this.index
    }
    setAttribute(name: string, attribute: BufferAttribute) {
      this.attributes[name] = {
        count: name === 'position' ? attribute.array.length / attribute.itemSize : undefined,
        getX: () => 0,
        getY: () => 0,
        getZ: () => 0,
      }
    }
    setIndex() {}
    computeVertexNormals() {}
    dispose() {}
  }
  class BufferAttribute {
    array: ArrayLike<number>
    itemSize: number

    constructor(array: ArrayLike<number>, itemSize: number) {
      this.array = array
      this.itemSize = itemSize
    }
  }
  class CanvasTexture {
    canvas: unknown
    private _needsUpdate = false

    constructor(canvas: unknown) {
      this.canvas = canvas
    }
    set needsUpdate(value: boolean) {
      this._needsUpdate = value
    }
    get needsUpdate() { return this._needsUpdate }
    dispose() {}
  }
  class Scene {
    add() {}
    remove() {}
  }
  class PerspectiveCamera {
    position: { set: ReturnType<typeof vi.fn> }
    aspect: number
    updateProjectionMatrix: ReturnType<typeof vi.fn>

    constructor() {
      this.position = { set: vi.fn() }
      this.aspect = 1
      this.updateProjectionMatrix = vi.fn()
    }
  }
  class WebGLRenderer {
    domElement: HTMLCanvasElement

    constructor() {
      if (diceMock.failRenderer) throw new Error('WebGL unavailable')
      this.domElement = document.createElement('canvas')
    }
    setSize(_width: number, _height: number) {
    }
    setPixelRatio() {}
    setClearColor() {}
    render() {}
    dispose() {}
  }
  class AmbientLight {}
  class DirectionalLight {
    position: { set: ReturnType<typeof vi.fn> }

    constructor() {
      this.position = { set: vi.fn() }
    }
  }
  class MeshStandardMaterial {
    map: unknown

    constructor({ map }: { map: unknown }) {
      this.map = diceMock.noMap ? undefined : map
    }
    dispose() {}
  }
  class Mesh {
    geometry: unknown
    material: unknown
    castShadow: boolean
    rotation: { x: number; y: number; z: number; set: ReturnType<typeof vi.fn> }

    constructor(geometry: unknown, material: unknown) {
      this.geometry = diceMock.noGeometry ? undefined : geometry
      this.material = diceMock.noMaterial ? undefined : material
      this.castShadow = false
      this.rotation = { x: 0, y: 0, z: 0, set: vi.fn() }
      diceMock.lastMesh = this
    }
  }

  class Vector3 {
    x: number
    y: number
    z: number

    constructor(x = 0, y = 0, z = 0) {
      this.x = x
      this.y = y
      this.z = z
    }
    crossVectors() {
      return this
    }
    normalize() {
      return this
    }
    add() {
      return this
    }
    divideScalar() {
      return this
    }
    clone() {
      return new Vector3(this.x, this.y, this.z)
    }
    project() {
      return this
    }
  }

  class Box3 {
    min = new Vector3(-1, -1, -1)
    max = new Vector3(1, 1, 1)
    setFromObject() { if (diceMock.throwBox) throw new Error('projection failed'); return this }
    isEmpty() { return diceMock.emptyBox }
  }

  class Quaternion {
    setFromUnitVectors() {
      return this
    }
  }

  class Euler {
    x = 0
    y = 0
    z = 0

    setFromQuaternion() {
      return this
    }
  }

  return {
    BufferGeometry,
    BufferAttribute,
    CanvasTexture,
    LinearFilter: 'LinearFilter',
    ClampToEdgeWrapping: 'ClampToEdgeWrapping',
    Scene,
    PerspectiveCamera,
    WebGLRenderer,
    AmbientLight,
    DirectionalLight,
    MeshStandardMaterial,
    Mesh,
    Vector3,
    Quaternion,
    Euler,
    Box3,
    MathUtils: { clamp: (value: number, min: number, max: number) => Math.min(Math.max(value, min), max) },
  }
})

beforeEach(() => {
  // SAFETY: the fake proxy resolves every request with `{ coverUrl }`, so the blob passed to createObjectURL has that exact field.
  vi.spyOn(URL, 'createObjectURL').mockImplementation((blob) => cast<{ coverUrl: string }>(blob).coverUrl)
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined)
  diceMock.lastMesh = null
  diceMock.throwBox = false
// SAFETY: partial 2D context stub covers only the surface Dice3D draws with; getContext resolves to this mock.
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
    cast<CanvasRenderingContext2D>({
      fillStyle: '',
      strokeStyle: '',
      lineWidth: 0,
      font: '',
      textAlign: 'left',
      textBaseline: 'top',
      fillRect: vi.fn(),
      strokeRect: vi.fn(),
      fillText: vi.fn(),
    }),
  )
  vi.stubGlobal('requestAnimationFrame', vi.fn())
  vi.stubGlobal('cancelAnimationFrame', vi.fn())
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})
it('switches to the exact-identity fallback when the WebGL context is lost', () => {
  const { container } = render(
    <Dice3D
      sides={6}
      value={3}
      faceArt={[
        {
          face: 3,
          issueId: 103,
          threadId: 3,
          coverUrl: 'https://covers.test/b1-context-loss.jpg',
          identityLabel: 'Fixture issue #103',
        },
      ]}
    />,
  )
  const canvas = container.querySelector('canvas')
  expect(canvas).not.toBeNull()

  act(() => {
    canvas?.dispatchEvent(new Event('webglcontextlost', { cancelable: true }))
  })

  const fallback = container.querySelector('[data-testid="dice-3d-fallback"]')
  expect(fallback).toHaveAttribute('data-die-face', '3')
  expect(fallback).toHaveAttribute('data-issue-id', '103')
  expect(fallback).toHaveTextContent('Fixture issue #103')
})

/** B3: renderer-side idle motion, hidden-page pause and reduced-motion settle. */
describe('Dice3D idle and authoritative spin lifecycle (#6046)', () => {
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

  it('rotates slowly on renderer time and pauses when the page is hidden', () => {
    const frames = frameDriver()
    const { unmount } = render(<Dice3D sides={6} value={1} />)
    const mesh = diceMock.lastMesh
    expect(mesh).not.toBeNull()

    // The first sample completes the initial face settle; idle starts on the next frame.
    frames.tick(1000)
    frames.tick(1016)
    const firstY = mesh?.rotation.y ?? 0
    expect(firstY).toBeGreaterThan(0)
    expect(firstY).toBeCloseTo(IDLE_Y_RADIANS_PER_MS * 16, 6)
    frames.tick(1066)
    expect((mesh?.rotation.y ?? 0) - firstY).toBeCloseTo(IDLE_Y_RADIANS_PER_MS * 50, 6)

    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden')
    act(() => { document.dispatchEvent(new Event('visibilitychange')) })
    const hiddenY = mesh?.rotation.y ?? 0
    frames.tick(4000)
    expect(mesh?.rotation.y).toBe(hiddenY)

    visibility.mockReturnValue('visible')
    act(() => { document.dispatchEvent(new Event('visibilitychange')) })
    frames.tick(4050)
    expect(mesh?.rotation.y).toBeGreaterThan(hiddenY)
    visibility.mockRestore()
    unmount()
  })

  it('keeps reduced-motion and idle-paused dice still while staying on the same face', () => {
    const frames = frameDriver()
    const { rerender, unmount } = render(<Dice3D sides={20} value={7} />)
    const mesh = diceMock.lastMesh
    frames.tick(100)
    frames.tick(116)
    expect(mesh?.rotation.y).toBeGreaterThan(0)
    rerender(<Dice3D sides={20} value={7} reducedMotion />)
    const stillY = mesh?.rotation.y ?? 0
    frames.tick(200)
    expect(mesh?.rotation.y).toBe(stillY)
    rerender(<Dice3D sides={20} value={7} reducedMotion={false} idlePaused />)
    frames.tick(300)
    expect(mesh?.rotation.y).toBe(stillY)
    unmount()
  })

  it('accelerates, decelerates and settles on every real face of all seven solids', () => {
    for (const sides of [2, 4, 6, 8, 10, 12, 20] as const) {
      for (const face of [1, sides] as const) {
        const frames = frameDriver()
        const onSettled = vi.fn()
        const art = Array.from({ length: sides }, (_, index) => ({
          face: index + 1,
          issueId: index === 0 ? 0 : 1000 + index,
          threadId: 8000 + index,
          coverUrl: null,
          identityLabel: `Fixture ${sides}/${index + 1}`,
        }))
        const { container, rerender, unmount } = render(
          <Dice3D sides={sides} value={1} faceArt={art} isRolling onSettled={onSettled} />,
        )
        const token = sides * 10 + face
        rerender(
          <Dice3D
            sides={sides}
            value={1}
            faceArt={art}
            isRolling
            onSettled={onSettled}
            spin={{
              token,
              face,
              issueId: face === 1 ? 0 : 1000 + face - 1,
              threadId: 8000 + face - 1,
              identityLabel: `Fixture ${sides}/${face}`,
            }}
          />,
        )

        // The commanded face is only reached after a visible traversal.
        frames.tick(1000)
        frames.tick(1400)
        const mesh = diceMock.lastMesh
        expect(onSettled).not.toHaveBeenCalled()
        const midX = mesh?.rotation.x ?? 0
        const midY = mesh?.rotation.y ?? 0
        expect(Math.abs(midX) + Math.abs(midY)).toBeGreaterThan(0.4)

        // Advance on the renderer's own clock, never a real-time wait.
        for (let at = 1500; at <= 1000 + SPIN_DURATION_MS + 100; at += 100) {
          frames.tick(at)
        }
        expect(onSettled).toHaveBeenCalledTimes(1)
        expect(onSettled).toHaveBeenCalledWith(token, face)

        const root = container.querySelector('.dice-3d')
        expect(root).toHaveAttribute('data-settled-face', String(face))
        expect(root).toHaveAttribute('data-settled-issue-id', String(face === 1 ? 0 : 1000 + face - 1))
        expect(root).toHaveAttribute('data-settled-thread-id', String(8000 + face - 1))
        expect(root).toHaveAttribute('data-settled-label', `Fixture ${sides}/${face}`)
        expect(root).toHaveAttribute('data-motion', 'settled')

        const target = getSettledFaceRotation(face, sides, null)
        expect(mesh?.rotation.set).toHaveBeenCalledWith(target.x, target.y, target.z)
        // A settled winner is presented, never continuously spinning.
        const stillX = mesh?.rotation.x ?? 0
        const stillY = mesh?.rotation.y ?? 0
        frames.tick(6000)
        expect(mesh?.rotation.x).toBe(stillX)
        expect(mesh?.rotation.y).toBe(stillY)
        expect(onSettled).toHaveBeenCalledTimes(1)
        unmount()
      }
    }
  })

  it('settles immediately for reduced motion and ignores a stale settle token', () => {
    const frames = frameDriver()
    const onSettled = vi.fn()
    const { rerender, unmount } = render(<Dice3D sides={2} value={1} reducedMotion />)
    rerender(
      <Dice3D
        sides={2}
        value={1}
        reducedMotion
        onSettled={onSettled}
        spin={{ token: 77, face: 2, issueId: 1002, threadId: 2 }}
      />,
    )
    frames.tick(1000)
    expect(onSettled).toHaveBeenCalledTimes(1)
    expect(onSettled).toHaveBeenCalledWith(77, 2)
    expect(diceMock.lastMesh?.rotation.x).toBeCloseTo(Math.PI, 6)

    rerender(
      <Dice3D
        sides={2}
        value={1}
        reducedMotion
        onSettled={onSettled}
        spin={{ token: 77, face: 1, issueId: 1001, threadId: 1 }}
      />,
    )
    frames.tick(2000)
    expect(onSettled).toHaveBeenCalledTimes(1)
    unmount()
  })

  it('rocks an idle coin on renderer time without letting it drift away from its face', () => {
    const frames = frameDriver()
    const { container, unmount } = render(<Dice3D sides={2} value={1} />)
    const mesh = diceMock.lastMesh

    // The first frame completes the initial face settle; rocking starts after it.
    frames.tick(1000)
    frames.tick(1016)
    const firstY = mesh?.rotation.y ?? 0
    const firstZ = mesh?.rotation.z ?? 0
    expect(firstY).toBeGreaterThan(0)
    expect(firstZ).toBeGreaterThan(0)
    expect(Math.abs(firstY)).toBeLessThanOrEqual(0.34)
    expect(Math.abs(firstZ)).toBeLessThanOrEqual(0.06)
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-motion', 'idle')

    frames.tick(1200)
    expect(Math.abs(mesh?.rotation.y ?? 0)).toBeLessThanOrEqual(0.34)
    expect(Math.abs(mesh?.rotation.z ?? 0)).toBeLessThanOrEqual(0.06)
    unmount()
  })

  it('holds a locked die stable across animation frames', () => {
    const frames = frameDriver()
    const { container, unmount } = render(<Dice3D sides={2} value={2} lockMotion />)
    const mesh = diceMock.lastMesh
    const settleCalls = mesh?.rotation.set.mock.calls.length ?? 0

    frames.tick(1000)
    frames.tick(1016)
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-motion', 'settled')
    expect(mesh?.rotation.set).toHaveBeenCalledWith(Math.PI, 0, 0)
    expect(mesh?.rotation.set.mock.calls.length).toBe(settleCalls)
    unmount()
  })
})



import { act, render, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import Dice3D, {
  getFaceRotation,
  getProjectedCenterOffsetPx,
  getSettledFaceRotation,
  IDLE_Y_RADIANS_PER_MS,
  SPIN_DURATION_MS,
} from '../components/Dice3D'
import { DEFAULT_DICE_RENDER_CONFIG, getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { cast } from '../utils/cast'

/**
 * Cover art loads through the authenticated image proxy (#6104). The fake
 * client resolves synchronously (a minimal thenable) so each test keeps driving
 * image load/error by hand; the blob URL stands in as the original cover URL.
 */
const proxyClient = vi.hoisted(() => ({
  get: vi.fn(),
  fail: false,
}))

vi.mock('../services/httpClient', () => ({
  defaultHttpClient: () => ({
    get: (path: string, config: { params: { url: string } }) => {
      proxyClient.get(path, config)
      const settled = (onOk: (blob: { coverUrl: string }) => void, onFail: () => void) => {
        if (proxyClient.fail) onFail()
        else onOk({ coverUrl: config.params.url })
      }
      return {
        then: (onOk: (blob: { coverUrl: string }) => void) => ({
          catch: (onFail: () => void) => settled(onOk, onFail),
        }),
      }
    },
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
  // SAFETY: hoisted mock accumulator starts empty and is only consumed by assertions that push number[] counts.
  geometryCounts: [] as number[],
  // UV buffers are captured verbatim so rim sampling can be checked against the painted atlas.
  uvBuffers: Array.of<ArrayLike<number>>(),
  geometryDisposals: 0,
  materialDisposals: 0,
  // SAFETY: renders only ever call setSize with [width, height] number tuples recorded verbatim.
  setSizeCalls: [] as Array<[number, number]>,
  drawImageCalls: Array.of<{ src: string | null; args: unknown[] }>(),
  contextText: Array.of<string>(),
  textureUpdates: 0,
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
      if (name === 'position') diceMock.geometryCounts.push(this.attributes[name].count ?? 0)
      if (name === 'uv') diceMock.uvBuffers.push(attribute.array)
    }
    setIndex() {}
    computeVertexNormals() {}
    dispose() { diceMock.geometryDisposals += 1 }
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
      if (value) diceMock.textureUpdates += 1
    }
    get needsUpdate() { return this._needsUpdate }
    dispose() { diceMock.materialDisposals += 1 }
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
    setSize(width: number, height: number) {
      diceMock.setSizeCalls.push([width, height])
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
    dispose() { diceMock.materialDisposals += 1 }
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
  diceMock.geometryCounts = []
  diceMock.uvBuffers = []
  diceMock.geometryDisposals = 0
  diceMock.materialDisposals = 0
  diceMock.setSizeCalls = []
  diceMock.drawImageCalls = []
  diceMock.contextText = []
  diceMock.textureUpdates = 0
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
      fillText: vi.fn((text: string) => { diceMock.contextText.push(text) }),
      drawImage: vi.fn((image: { src?: string }, ...args: unknown[]) => {
        diceMock.drawImageCalls.push({ src: image.src ?? null, args })
      }),
    }),
  )
  vi.stubGlobal('requestAnimationFrame', vi.fn())
  vi.stubGlobal('cancelAnimationFrame', vi.fn())
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('renders dice container', () => {
  render(<Dice3D sides={6} value={3} />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
})

it('builds each supported geometry and handles animation/value changes', () => {
  for (const sides of [2, 4, 6, 8, 10, 12, 20, 30, 50, 100] as const) {
    const { unmount } = render(
      <Dice3D sides={sides} value={sides > 1 ? sides - 1 : 1} isRolling showValue={false} color={0xffaa00} />,
    )
    expect(document.querySelector('.dice-3d')).toBeInTheDocument()
    unmount()
  }
  const { rerender } = render(<Dice3D sides={6} value={1} isRolling={false} />)
  rerender(<Dice3D sides={6} value={6} isRolling />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  expect(diceMock.geometryCounts.length).toBeGreaterThanOrEqual(10)
})

it('renders a distinct two-faced coin and lands on the correct face', () => {
  const { rerender, unmount } = render(<Dice3D sides={2} value={1} lockMotion />)
  // The coin uses a 64-segment circular face and beveled rim, never a d6.
  expect(diceMock.geometryCounts.at(-1)).toBeGreaterThan(100)
  expect(diceMock.lastMesh?.rotation.set).toHaveBeenLastCalledWith(0, 0, 0)

  rerender(<Dice3D sides={2} value={2} lockMotion />)
  expect(diceMock.lastMesh?.rotation.set).toHaveBeenLastCalledWith(Math.PI, 0, 0)

  // Stale result values from a previous, larger die cannot produce face 3.
  rerender(<Dice3D sides={2} value={3} lockMotion />)
  expect(diceMock.lastMesh?.rotation.set).toHaveBeenLastCalledWith(0, 0, 0)
  unmount()
})

it('paints the approved edge token into the atlas band and samples it on the d2 rim', () => {
  const config = getDiceRenderConfigForSides(2)
  type RecordedPaint = { color: string; x: number; y: number; width: number; height: number }
  const paints: RecordedPaint[] = []
  type RecordingContext = {
    fillStyle: string
    strokeStyle: string
    lineWidth: number
    font: string
    textAlign: string
    textBaseline: string
    fillRect: ReturnType<typeof vi.fn>
    strokeRect: ReturnType<typeof vi.fn>
    fillText: ReturnType<typeof vi.fn>
    drawImage: ReturnType<typeof vi.fn>
  }
  const context: RecordingContext = {
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 0,
    font: '',
    textAlign: 'left',
    textBaseline: 'top',
    fillRect: vi.fn((x: number, y: number, width: number, height: number) => {
      paints.push({ color: context.fillStyle, x, y, width, height })
    }),
    strokeRect: vi.fn(),
    fillText: vi.fn(),
    drawImage: vi.fn(),
  }
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
    cast<CanvasRenderingContext2D>(context),
  )

  render(<Dice3D sides={2} value={1} lockMotion />)

  const cols = Math.ceil(Math.sqrt(2))
  const rows = Math.ceil(2 / cols)
  const canvasWidth = config.tileSize * cols
  const canvasHeight = config.tileSize * rows
  // CanvasTexture flips Y: geometry UV (u, v) samples atlas pixel (u*width, (1-v)*height).
  const colorAt = (u: number, v: number): string | undefined => {
    const x = u * canvasWidth
    const y = (1 - v) * canvasHeight
    let color: string | undefined
    for (const paint of paints) {
      if (x >= paint.x && x <= paint.x + paint.width && y >= paint.y && y <= paint.y + paint.height) {
        color = paint.color
      }
    }
    return color
  }
  const uv = diceMock.uvBuffers.at(-1)
  expect(uv).toBeDefined()
  const sampled = new Set<string>()
  for (let index = 0; index < (uv?.length ?? 0); index += 2) {
    const color = colorAt(uv?.[index] ?? 0, uv?.[index + 1] ?? 0)
    if (color) sampled.add(color)
  }

  expect(paints).toContainEqual({
    color: config.edgeColor,
    x: 0,
    y: 0,
    width: canvasWidth,
    height: canvasHeight,
  })
  expect(sampled.has(config.edgeColor), 'the d2 rim must sample the edge-coloured atlas margin').toBe(true)
  expect(sampled.has(config.backgroundColor), 'lit faces must still sample the face background').toBe(true)
})

it('falls back to a six-sided geometry for an unsupported side count', () => {
  const before = diceMock.geometryCounts.length
  // SAFETY: sides=7 is deliberately outside the supported set to exercise the geometry fallback branch.
  render(<Dice3D sides={7 as never} value={1} />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  expect(diceMock.geometryCounts.length).toBeGreaterThan(before)
})

it('applies the d10 auto-centering render option', () => {
  render(
    <Dice3D
      sides={10}
      value={5}
      renderConfig={{
        ...DEFAULT_DICE_RENDER_CONFIG,
        global: { ...DEFAULT_DICE_RENDER_CONFIG.global, d10AutoCenter: true },
      }}
    />,
  )
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
})

it('renders safely when WebGL initialization fails', () => {
  diceMock.failRenderer = true
  expect(() => render(<Dice3D sides={6} value={1} />)).not.toThrow()
  diceMock.failRenderer = false
})

it('handles non-indexed geometry and an empty projected bounding box', () => {
  diceMock.noIndex = true
  diceMock.emptyBox = true
  const { unmount } = render(<Dice3D sides={6} value={2} lockMotion />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
  diceMock.noIndex = false
  diceMock.emptyBox = false
})

it('switches animation modes for rolling, frozen, and locked presentation', () => {
  const { rerender, unmount } = render(<Dice3D sides={6} value={2} isRolling />)
  rerender(<Dice3D sides={6} value={3} freeze />)
  rerender(<Dice3D sides={6} value={4} lockMotion />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
})

it('runs rolling, locked, frozen, and idle animation branches', () => {
  let nextFrame: FrameRequestCallback | undefined
  vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
    nextFrame = callback
    return 1
  }))
  const onRollComplete = vi.fn()
  const { rerender, unmount } = render(
    <Dice3D sides={6} value={2} isRolling onRollComplete={onRollComplete} />,
  )
  nextFrame?.(0)
  expect(diceMock.lastMesh?.rotation.x).toBeGreaterThan(0)
  const rollingX = diceMock.lastMesh?.rotation.x
  rerender(<Dice3D sides={6} value={3} freeze />)
  for (let frame = 1; frame < 25; frame += 1) nextFrame?.(frame)
  rerender(<Dice3D sides={6} value={4} isRolling />)
  nextFrame?.(2)
  expect(diceMock.lastMesh?.rotation.x).toBeGreaterThan(rollingX ?? 0)
  rerender(<Dice3D sides={6} value={5} />)
  nextFrame?.(3)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
  expect(diceMock.geometryDisposals).toBeGreaterThan(0)
  expect(diceMock.materialDisposals).toBeGreaterThan(0)
})

it('falls back cleanly when canvas or WebGL initialization is unavailable', () => {
  const context = vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null)
  expect(() => render(<Dice3D sides={6} value={1} />)).toThrow('Unable to create 2D canvas context')
  context.mockRestore()

  diceMock.failRenderer = true
  const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
  const { container } = render(<Dice3D sides={6} value={1} />)
  expect(container.querySelector('.dice-3d')).toBeInTheDocument()
  expect(errorSpy).toHaveBeenCalledWith('WebGL initialization failed:', expect.any(Error))
  errorSpy.mockRestore()
  diceMock.failRenderer = false
})

it('disposes dice materials that do not have a texture map', () => {
  diceMock.noMap = true
  const { unmount } = render(<Dice3D sides={6} value={1} />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
  diceMock.noMap = false
})

it('cleans up meshes that have no geometry or material', () => {
  diceMock.noGeometry = true
  diceMock.noMaterial = true
  const { unmount } = render(<Dice3D sides={6} value={1} />)
  expect(document.querySelector('.dice-3d')).toBeInTheDocument()
  unmount()
  diceMock.noGeometry = false
  diceMock.noMaterial = false
})

it('rebuilds and disposes the previous mesh when render inputs change', () => {
  const { rerender, unmount } = render(<Dice3D sides={6} value={1} color={0xffffff} />)
  rerender(<Dice3D sides={8} value={2} color={0xff0000} />)
  expect(diceMock.geometryDisposals).toBeGreaterThan(0)
  unmount()
})

it('returns safe projection and rotation fallbacks for malformed render state', () => {
  diceMock.throwBox = true
  // SAFETY: the projection util is called with intentionally empty mesh/camera stubs to exercise its error fallback.
  expect(getProjectedCenterOffsetPx({} as THREE.Mesh, {} as THREE.PerspectiveCamera, 200, 200)).toEqual({ x: 0, y: 0 })
  diceMock.throwBox = false
  expect(getFaceRotation(1, null)).toEqual({ x: 0, y: 0, z: 0 })
})

it('projects a populated box and resolves a known face normal', () => {
  const normal = new THREE.Vector3(0, 0, 1)
  expect(getFaceRotation(1, new Map([[1, normal]]))).toEqual({ x: 0, y: 0, z: 0 })
  // SAFETY: the populated-box projection path uses stub mesh/camera objects whose own properties are never read.
  expect(getProjectedCenterOffsetPx({} as THREE.Mesh, {} as THREE.PerspectiveCamera, 200, 100)).toEqual({ x: -0, y: 0 })
})

it('completes a settled face animation callback', () => {
  let nextFrame: FrameRequestCallback | undefined
  vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
    nextFrame = callback
    return 1
  }))
  const onRollComplete = vi.fn()
  const { rerender } = render(<Dice3D sides={6} value={1} onRollComplete={onRollComplete} />)
  rerender(<Dice3D sides={6} value={2} onRollComplete={onRollComplete} />)
  nextFrame?.(1)
  expect(onRollComplete).toHaveBeenCalled()
})

it('resizes the renderer when a hidden container becomes visible', () => {
  let resizeCallback: ResizeObserverCallback | undefined
  const observe = vi.fn()
  const disconnect = vi.fn()
  class ResizeObserverMock {
    constructor(callback: ResizeObserverCallback) {
      resizeCallback = callback
    }
    observe = observe
    disconnect = disconnect
    unobserve = vi.fn()
  }
  vi.stubGlobal('ResizeObserver', ResizeObserverMock)

  const { container, unmount } = render(<Dice3D sides={4} value={1} />)
  // SAFETY: Dice3D always mounts the .dice-3d container div, so the selector result is the expected element here.
  const dieContainer = container.querySelector('.dice-3d') as HTMLDivElement
  expect(observe).toHaveBeenCalledWith(dieContainer)

  // Mounted while hidden: zero-sized container must not resize the renderer.
  Object.defineProperty(dieContainer, 'clientWidth', { configurable: true, value: 0 })
  Object.defineProperty(dieContainer, 'clientHeight', { configurable: true, value: 0 })
  act(() => {
    // SAFETY: mocked ResizeObserver entry objects carry no fields; the callback only inspects the entry list length.
    resizeCallback?.([], {} as ResizeObserver)
  })
  expect(diceMock.setSizeCalls.at(-1)).toEqual([200, 200])

  // Revealed at a smaller size: the renderer must track the container instead
  // of staying at the mount-time fallback size.
  Object.defineProperty(dieContainer, 'clientWidth', { configurable: true, value: 40 })
  Object.defineProperty(dieContainer, 'clientHeight', { configurable: true, value: 40 })
  act(() => {
    // SAFETY: mocked ResizeObserver entry objects carry no fields; the callback only inspects the entry list length.
    resizeCallback?.([], {} as ResizeObserver)
  })
  expect(diceMock.setSizeCalls.at(-1)).toEqual([40, 40])

  // A repeat callback at the same size must be a no-op.
  const callsAfterFirstResize = diceMock.setSizeCalls.length
  act(() => {
    // SAFETY: mocked ResizeObserver entry objects carry no fields; the callback only inspects the entry list length.
    resizeCallback?.([], {} as ResizeObserver)
  })
  expect(diceMock.setSizeCalls).toHaveLength(callsAfterFirstResize)

  unmount()
  expect(disconnect).toHaveBeenCalled()
})

it('skips resize observation when ResizeObserver is unavailable', () => {
  vi.stubGlobal('ResizeObserver', undefined)

  const { unmount } = render(<Dice3D sides={4} value={1} />)

  unmount()
})

interface FakeCoverImage {
  src: string
  crossOrigin: string
  decoding: string
  complete: boolean
  naturalWidth: number
  naturalHeight: number
  load: () => void
  fail: () => void
}

function stubDiceImages() {
  const instances: FakeCoverImage[] = []

  class FakeImage {
    crossOrigin = ''
    decoding = ''
    complete = false
    naturalWidth = 0
    naturalHeight = 0
    private _src = ''
    private listeners = new Map<string, Set<() => void>>()
    dispatchEvent(event: Event) {
      for (const listener of this.listeners.get(event.type) ?? []) listener()
      return true
    }

    set src(value: string) {
      this._src = value
      instances.push(this)
    }
    get src() { return this._src }
    addEventListener(type: string, listener: () => void) {
      const listeners = this.listeners.get(type) ?? new Set<() => void>()
      listeners.add(listener)
      this.listeners.set(type, listeners)
    }
    removeEventListener(type: string, listener: () => void) {
      this.listeners.get(type)?.delete(listener)
    }
    load() {
      this.complete = true
      this.naturalWidth = 400
      this.naturalHeight = 600
      for (const listener of this.listeners.get('load') ?? []) listener()
    }
    fail() {
      for (const listener of this.listeners.get('error') ?? []) listener()
    }
  }

  vi.stubGlobal('Image', FakeImage)
  proxyClient.fail = false
  proxyClient.get.mockClear()
  return { instances }
}

it('draws center-cropped exact covers into every occupied comic face', async () => {
  const images = stubDiceImages()
  const art = Array.from({ length: 6 }, (_, index) => ({
    face: index + 1,
    issueId: index === 0 ? 0 : index + 100,
    threadId: 800 + index,
    coverUrl: `https://covers.test/b1-full-d6-${index + 1}.jpg`,
    identityLabel: `Fixture issue #${index === 0 ? 0 : index + 100}`,
  }))

  const { container } = render(<Dice3D sides={6} value={3} faceArt={art} />)
  const root = container.querySelector('.dice-3d')
  expect(diceMock.drawImageCalls).toHaveLength(0)
  expect(diceMock.contextText).not.toContain('Loading…')
  expect(diceMock.contextText).toEqual(expect.arrayContaining(['1', '2', '3', '4', '5', '6']))
  expect(root).toHaveAttribute('data-art-ready', 'false')

  act(() => {
    for (const image of images.instances) image.load()
  })

  expect(images.instances).toHaveLength(6)
  expect(diceMock.drawImageCalls).toHaveLength(6)
  expect(diceMock.drawImageCalls[0].args.slice(0, 4)).toEqual([0, 100, 400, 400])
  expect(diceMock.textureUpdates).toBeGreaterThanOrEqual(6)
  await waitFor(() => expect(root).toHaveAttribute('data-art-ready', 'true'))
})

it('distinguishes missing artwork from unused faces on the atlas', () => {
  const images = stubDiceImages()
  const art = [
    { face: 1, issueId: 0, threadId: 1, coverUrl: null, identityLabel: 'Fixture issue #0' },
    {
      face: 2,
      issueId: 101,
      threadId: 2,
      coverUrl: 'https://covers.test/b1-missing-d6-2.jpg',
      identityLabel: 'Fixture issue #101',
    },
  ]

  render(<Dice3D sides={6} value={1} faceArt={art} />)
  act(() => {
    for (const image of images.instances) image.load()
  })

  expect(diceMock.drawImageCalls).toHaveLength(1)
  expect(diceMock.contextText).toContain('1')
  expect(diceMock.contextText).toContain('—')
  expect(diceMock.contextText).not.toContain('No art')
  expect(diceMock.contextText).not.toContain('Loading…')
})

it('shows number fallback when a cover request fails', async () => {
  const images = stubDiceImages()
  const { container } = render(
    <Dice3D
      sides={6}
      value={1}
      faceArt={[
        {
          face: 1,
          issueId: 0,
          threadId: 1,
          coverUrl: 'https://covers.test/b1-failed-cover.jpg',
          identityLabel: 'Fixture issue #0',
        },
      ]}
    />,
  )

  expect(diceMock.contextText).toContain('1')
  expect(diceMock.contextText).not.toContain('Loading…')
  expect(container.querySelector('.dice-3d')).toHaveAttribute('data-art-ready', 'false')

  act(() => { images.instances[0]?.fail() })

  expect(diceMock.drawImageCalls).toHaveLength(0)
  expect(diceMock.contextText).toContain('1')
  expect(diceMock.contextText).not.toContain('Loading…')
  await waitFor(() =>
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-art-ready', 'true'),
  )
})

it('shows numeric face labels during d2 cover loading and preserves fallback on error', async () => {
  const images = stubDiceImages()
  const { container } = render(
    <Dice3D
      sides={2}
      value={1}
      faceArt={[
        { face: 1, issueId: 10, threadId: 1, coverUrl: 'https://covers.test/d2-face-1.jpg', identityLabel: 'Face 1' },
        { face: 2, issueId: 11, threadId: 2, coverUrl: 'https://covers.test/d2-face-2.jpg', identityLabel: 'Face 2' },
      ]}
    />,
  )

  expect(diceMock.contextText).toContain('1')
  expect(diceMock.contextText).toContain('2')
  expect(diceMock.contextText).not.toContain('Loading…')
  expect(container.querySelector('.dice-3d')).toHaveAttribute('data-art-ready', 'false')

  act(() => { images.instances[0]?.load() })
  act(() => { images.instances[1]?.fail() })

  expect(diceMock.drawImageCalls).toHaveLength(1)
  expect(diceMock.contextText).toContain('2')
  expect(diceMock.contextText).not.toContain('Loading…')
  await waitFor(() =>
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-art-ready', 'true'),
  )
})

it('shows numeric face labels during cover loading across denominations', () => {
  for (const sides of [4, 6, 8, 10, 12, 20] as const) {
    diceMock.contextText = []
    diceMock.drawImageCalls = []
    diceMock.textureUpdates = 0
    const images = stubDiceImages()
    const art = Array.from({ length: sides }, (_, index) => ({
      face: index + 1,
      issueId: index + 1,
      threadId: index + 1,
      coverUrl: `https://covers.test/d${sides}-face-${index + 1}.jpg`,
      identityLabel: `Face ${index + 1}`,
    }))

    const { unmount } = render(<Dice3D sides={sides} value={1} faceArt={art} />)

    expect(diceMock.contextText).not.toContain('Loading…')
    expect(diceMock.contextText).toContain('1')
    expect(diceMock.contextText).toContain(String(sides))

    act(() => {
      for (const image of images.instances) image.fail()
    })

    expect(diceMock.contextText).not.toContain('Loading…')
    expect(diceMock.contextText).toContain('1')
    unmount()
  }
})

it('fetches covers through the authenticated proxy, never directly from the provider', () => {
  const images = stubDiceImages()
  const coverUrl = 'https://comicvine.gamespot.com/a/uploads/scale_large/0/40/1-proxy.jpg'
  const { unmount } = render(
    <Dice3D sides={6} value={1} faceArt={[{ face: 1, issueId: 0, threadId: 1, coverUrl, identityLabel: 'Fixture issue #0' }]} />,
  )
  expect(proxyClient.get).toHaveBeenCalledWith('/v2/images/proxy', expect.objectContaining({
    params: { url: coverUrl.replace('scale_large', 'scale_small') },
    responseType: 'blob',
  }))
  expect(images.instances[0]?.crossOrigin).toBe('')
  unmount()
})

it('keeps the numeric face when the proxy fetch fails', () => {
  stubDiceImages()
  proxyClient.fail = true
  const { unmount } = render(
    <Dice3D sides={6} value={1} faceArt={[{ face: 1, issueId: 0, threadId: 1, coverUrl: 'https://comicvine.gamespot.com/a/uploads/x/fail.jpg', identityLabel: 'Fixture issue #0' }]} />,
  )
  expect(diceMock.drawImageCalls).toHaveLength(0)
  unmount()
})

it('replaces artwork and disposes the previous GPU texture', () => {
  const images = stubDiceImages()
  const firstUrl = 'https://covers.test/b1-replace-first.jpg'
  const secondUrl = 'https://covers.test/b1-replace-second.jpg'
  const art = (coverUrl: string) => [
    { face: 1, issueId: 0, threadId: 1, coverUrl, identityLabel: 'Fixture issue #0' },
  ]

  const { rerender, unmount } = render(<Dice3D sides={6} value={1} faceArt={art(firstUrl)} />)
  act(() => { images.instances[0]?.load() })
  expect(diceMock.drawImageCalls.some((call) => call.src === firstUrl)).toBe(true)

  const disposalsBeforeReplace = diceMock.materialDisposals
  rerender(<Dice3D sides={6} value={1} faceArt={art(secondUrl)} />)
  act(() => { images.instances.at(-1)?.load() })
  expect(diceMock.drawImageCalls.some((call) => call.src === secondUrl)).toBe(true)
  expect(diceMock.materialDisposals).toBeGreaterThan(disposalsBeforeReplace)
  unmount()
})

it('does not rebuild the atlas when equivalent face art arrives as a fresh array', async () => {
  const images = stubDiceImages()
  const art = () => [
    { face: 1, issueId: 0, threadId: 1, coverUrl: 'https://covers.test/b1-stable.jpg', identityLabel: 'Fixture #0' },
  ]
  const { container, rerender, unmount } = render(
    <Dice3D sides={6} value={1} faceArt={art()} />,
  )
  act(() => { images.instances[0]?.load() })
  const root = container.querySelector('.dice-3d')
  await waitFor(() => expect(root).toHaveAttribute('data-art-ready', 'true'))
  const meshBefore = diceMock.lastMesh
  const geometryDisposalsBefore = diceMock.geometryDisposals
  const materialDisposalsBefore = diceMock.materialDisposals

  // A parent render produces a new array with identical issue/thread/cover
  // tuples. The mesh, texture and art-ready state must survive it (#6086).
  rerender(<Dice3D sides={6} value={1} faceArt={art()} />)

  expect(diceMock.lastMesh).toBe(meshBefore)
  expect(diceMock.geometryDisposals).toBe(geometryDisposalsBefore)
  expect(diceMock.materialDisposals).toBe(materialDisposalsBefore)
  expect(images.instances).toHaveLength(1)
  expect(container.querySelector('.dice-3d')).toHaveAttribute('data-art-ready', 'true')
  unmount()
})

it('reapplies the settled face after a legitimate artwork rebuild', async () => {
  const images = stubDiceImages()
  const art = (coverUrl: string) => [
    { face: 2, issueId: 102, threadId: 2, coverUrl, identityLabel: 'Fixture #102' },
  ]
  const { container, rerender, unmount } = render(
    <Dice3D sides={2} value={2} lockMotion faceArt={art('https://covers.test/b1-settle-a.jpg')} />,
  )
  act(() => { images.instances[0]?.load() })
  await waitFor(() =>
    expect(container.querySelector('.dice-3d')).toHaveAttribute('data-art-ready', 'true'),
  )
  expect(diceMock.lastMesh?.rotation.set).toHaveBeenCalledWith(Math.PI, 0, 0)

  // Only the cover changes: the new mesh is unrotated until the settle effect
  // reapplies the same winning face value.
  rerender(<Dice3D sides={2} value={2} lockMotion faceArt={art('https://covers.test/b1-settle-b.jpg')} />)
  expect(diceMock.geometryDisposals).toBeGreaterThan(0)
  expect(diceMock.lastMesh?.rotation.set).toHaveBeenCalledWith(Math.PI, 0, 0)
  unmount()
})

it('keeps exact identity in the fallback when WebGL is unavailable', () => {
  diceMock.failRenderer = true
  const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
  const { container } = render(
    <Dice3D
      sides={2}
      value={2}
      faceArt={[
        { face: 1, issueId: 0, threadId: 1, coverUrl: null },
        { face: 2, issueId: 101, threadId: 2, coverUrl: null, identityLabel: 'Fixture issue #101' },
      ]}
    />,
  )

  const fallback = container.querySelector('[data-testid="dice-3d-fallback"]')
  expect(fallback).toHaveAttribute('data-die-face', '2')
  expect(fallback).toHaveAttribute('data-issue-id', '101')
  expect(fallback).toHaveTextContent('Fixture issue #101')
  errorSpy.mockRestore()
  diceMock.failRenderer = false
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

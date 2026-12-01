import { afterEach, beforeEach, vi } from 'vitest'
import { cast } from '../../utils/cast'

/**
 * Shared Vitest harness for Dice3D suites.
 *
 * The Three.js and image-proxy doubles are registered from each test file with
 * `vi.mock('three', async () => (await import('./testUtils/dice3dHarness')).createThreeMock())`
 * so both the component suite and the dedicated motion suite observe the same
 * fake mesh/rotation state without duplicating the doubles.
 */
export const proxyClient = {
  get: vi.fn(),
  fail: false,
}

export function createHttpClientMock() {
  return {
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
  }
}

export const diceMock = {
  failRenderer: false,
  noIndex: false,
  emptyBox: false,
  noMap: false,
  noGeometry: false,
  noMaterial: false,
  throwBox: false,
  // SAFETY: mock accumulator starts empty and is only consumed by assertions that push number[] counts.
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
}

export function createThreeMock() {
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
}

/** Re-registers the per-test browser doubles and resets captured state. */
export function installDice3DHarness() {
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
}

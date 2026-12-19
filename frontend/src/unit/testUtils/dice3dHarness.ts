import { afterEach, beforeEach, vi } from 'vitest'
import { cast } from '../../utils/cast'

/**
 * Shared Vitest harness for Dice3D suites.
 *
 * The Three.js double is registered from each test file with
 * `vi.mock('three', async () => (await import('./testUtils/dice3dHarness')).createThreeMock())`
 * so both the component suite and the dedicated motion suite observe the same
 * fake mesh/rotation state without duplicating the doubles.
 */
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
  // SAFETY: viewport calls are recorded verbatim as [x, y, width, height] tuples (#7129).
  setViewportCalls: [] as Array<[number, number, number, number]>,
  // SAFETY: scissor calls are recorded verbatim as [x, y, width, height] tuples (#7129).
  setScissorCalls: [] as Array<[number, number, number, number]>,
  // SAFETY: pixel-ratio calls are recorded verbatim as numbers (#7129).
  setPixelRatioCalls: [] as number[],
  // SAFETY: prefixed mesh slot stays null until a Mesh is constructed, so the union is only read post-assignment.
  lastMesh: null as { rotation: { x: number; y: number; z: number; set: ReturnType<typeof vi.fn> }; position: { x: number; y: number; z: number; set: ReturnType<typeof vi.fn> } } | null,
  // SAFETY: the camera double is created once per mount; tests read the last one after a frame.
  lastCamera: null as { position: { x: number; y: number; z: number; set: ReturnType<typeof vi.fn> } } | null,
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
    boundingSphere: { radius: number } | null = null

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
    computeBoundingSphere() { this.boundingSphere = { radius: 1.2 } }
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
    }
    get needsUpdate() { return this._needsUpdate }
    dispose() { diceMock.materialDisposals += 1 }
  }
  class Scene {
    add() {}
    remove() {}
  }
  class PerspectiveCamera {
    position: { x: number; y: number; z: number; set: ReturnType<typeof vi.fn> }
    aspect: number
    updateProjectionMatrix: ReturnType<typeof vi.fn>
    updateMatrixWorld: ReturnType<typeof vi.fn>

    constructor() {
      this.position = {
        x: 0,
        y: 0,
        z: 0,
        set: vi.fn((x: number, y: number, z: number) => {
          this.position.x = x
          this.position.y = y
          this.position.z = z
        }),
      }
      this.aspect = 1
      this.updateProjectionMatrix = vi.fn()
      this.updateMatrixWorld = vi.fn()
      diceMock.lastCamera = this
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
    setPixelRatio(ratio: number) {
      diceMock.setPixelRatioCalls.push(ratio)
    }
    setViewport(x: number, y: number, width: number, height: number) {
      diceMock.setViewportCalls.push([x, y, width, height])
    }
    setScissor(x: number, y: number, width: number, height: number) {
      diceMock.setScissorCalls.push([x, y, width, height])
    }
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
    position: { x: number; y: number; z: number; set: ReturnType<typeof vi.fn> }

    constructor(geometry: unknown, material: unknown) {
      this.geometry = diceMock.noGeometry ? undefined : geometry
      this.material = diceMock.noMaterial ? undefined : material
      this.castShadow = false
      this.rotation = {
        x: 0,
        y: 0,
        z: 0,
        set: vi.fn((x: number, y: number, z: number) => {
          this.rotation.x = x
          this.rotation.y = y
          this.rotation.z = z
        }),
      }
      this.position = {
        x: 0,
        y: 0,
        z: 0,
        set: vi.fn((x: number, y: number, z: number) => {
          this.position.x = x
          this.position.y = y
          this.position.z = z
        }),
      }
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
    set(x: number, y: number, z: number) {
      this.x = x
      this.y = y
      this.z = z
      return this
    }
    applyQuaternion(q: { x: number; y: number; z: number; w: number }) {
      const { x, y, z } = this
      const crossX = q.y * z - q.z * y
      const crossY = q.z * x - q.x * z
      const crossZ = q.x * y - q.y * x
      this.x = x + 2 * (q.w * crossX + (q.y * crossZ - q.z * crossY))
      this.y = y + 2 * (q.w * crossY + (q.z * crossX - q.x * crossZ))
      this.z = z + 2 * (q.w * crossZ + (q.x * crossY - q.y * crossX))
      return this
    }
    add(vector: { x: number; y: number; z: number }) {
      this.x += vector.x
      this.y += vector.y
      this.z += vector.z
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
    x: number
    y: number
    z: number
    w: number

    constructor(x = 0, y = 0, z = 0, w = 1) {
      this.x = x
      this.y = y
      this.z = z
      this.w = w
    }

    setFromUnitVectors() {
      return this
    }
    setFromEuler(euler: { x: number; y: number; z: number }) {
      const [x, y, z] = [euler.x / 2, euler.y / 2, euler.z / 2]
      const [a, b, c] = [Math.cos(x), Math.cos(y), Math.cos(z)]
      const [d, e, f] = [Math.sin(x), Math.sin(y), Math.sin(z)]
      this.x = d * b * c + a * e * f
      this.y = a * e * c - d * b * f
      this.z = a * b * f + d * e * c
      this.w = a * b * c - d * e * f
      return this
    }
    slerp(target: Quaternion, t: number) {
      const dot = this.x * target.x + this.y * target.y + this.z * target.z + this.w * target.w
      const target2: Quaternion = dot < 0 ? new Quaternion(-target.x, -target.y, -target.z, -target.w) : target
      const cosTheta = Math.min(1, Math.max(-1, dot))
      const sinTheta = Math.sqrt(Math.max(0, 1 - cosTheta * cosTheta))
      if (sinTheta < 1e-12) return this
      const theta = Math.atan2(sinTheta, cosTheta)
      const s = Math.sin((1 - t) * theta) / sinTheta
      const other = Math.sin(t * theta) / sinTheta
      this.x = this.x * s + target2.x * other
      this.y = this.y * s + target2.y * other
      this.z = this.z * s + target2.z * other
      this.w = this.w * s + target2.w * other
      return this
    }
  }

  class Euler {
    x = 0
    y = 0
    z = 0

    constructor(x = 0, y = 0, z = 0) {
      this.x = x
      this.y = y
      this.z = z
    }

    setFromQuaternion(quaternion: Quaternion) {
      const { x, y, z, w } = quaternion
      const m13 = 2 * (x * z + y * w)
      this.y = Math.asin(Math.min(1, Math.max(-1, m13)))
      if (Math.abs(m13) < 0.9999999) {
        this.x = Math.atan2(2 * (x * w - y * z), 1 - 2 * (x * x + y * y))
        this.z = Math.atan2(2 * (z * w - x * y), 1 - 2 * (y * y + z * z))
      } else {
        this.x = Math.atan2(2 * (y * z + x * w), 1 - 2 * (x * x + z * z))
        this.z = 0
      }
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
    diceMock.geometryCounts = []
    diceMock.uvBuffers = []
    diceMock.geometryDisposals = 0
    diceMock.materialDisposals = 0
    diceMock.setSizeCalls = []
    diceMock.setViewportCalls = []
    diceMock.setScissorCalls = []
    diceMock.setPixelRatioCalls = []
    diceMock.lastMesh = null
    diceMock.lastCamera = null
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
        drawImage: vi.fn(),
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

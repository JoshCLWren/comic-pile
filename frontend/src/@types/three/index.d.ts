declare module 'three' {
  export const LinearFilter: number
  export const ClampToEdgeWrapping: number

  export class BufferAttribute {
    constructor(array: ArrayLike<number>, itemSize: number)
    readonly count: number
    getX(index: number): number
    getY(index: number): number
    getZ(index: number): number
  }

  export class BufferGeometry {
    boundingSphere: { radius: number } | null
    computeBoundingSphere(): void
    setAttribute(name: string, attribute: BufferAttribute): this
    getAttribute(name: string): BufferAttribute
    setIndex(attribute: BufferAttribute): this
    getIndex(): BufferAttribute | null
    index: BufferAttribute | null
    toNonIndexed(): BufferGeometry
    computeVertexNormals(): void
    dispose(): void
  }

  export class PlaneGeometry extends BufferGeometry {
    constructor(width?: number, height?: number)
  }

  export class BoxGeometry extends BufferGeometry {
    constructor(width?: number, height?: number, depth?: number)
  }

  export class TetrahedronGeometry extends BufferGeometry {
    constructor(radius?: number, detail?: number)
  }

  export class OctahedronGeometry extends BufferGeometry {
    constructor(radius?: number, detail?: number)
  }

  export class DodecahedronGeometry extends BufferGeometry {
    constructor(radius?: number, detail?: number)
  }

  export class IcosahedronGeometry extends BufferGeometry {
    constructor(radius?: number, detail?: number)
  }

  export class Matrix4 {
    elements: number[]
    makeRotationFromEuler(euler: Euler): this
  }

  export class CanvasTexture {
    constructor(canvas: HTMLCanvasElement)
    generateMipmaps: boolean
    minFilter: number
    magFilter: number
    wrapS: number
    wrapT: number
    needsUpdate: boolean
    dispose(): void
  }

  export class Object3D {
    position: Vector3
    rotation: {
      x: number
      y: number
      z: number
      set(x: number, y: number, z: number): void
    }
    quaternion: Quaternion
    castShadow: boolean
    receiveShadow: boolean
    visible: boolean
    matrixWorld: { elements: number[] }
    updateMatrixWorld(force?: boolean): void
    onAfterRender: () => void
  }

  export class Group extends Object3D {
    constructor()
    add(...objects: Object3D[]): this
  }

  export class Scene {
    add(...objects: Object3D[]): void
    remove(...objects: Object3D[]): void
  }

  export class PerspectiveCamera {
    constructor(fov: number, aspect: number, near: number, far: number)
    fov: number
    position: Vector3
    aspect: number
    rotation: { set(x: number, y: number, z: number): void }
    matrixWorldInverse: { elements: number[] }
    projectionMatrix: { elements: number[] }
    updateMatrixWorld(force?: boolean): void
    updateProjectionMatrix(): void
    setViewOffset(fullWidth: number, fullHeight: number, x: number, y: number, width: number, height: number): void
  }

  export class WebGLRenderer {
    constructor(options?: { antialias?: boolean; alpha?: boolean })
    domElement: HTMLCanvasElement
    shadowMap?: { enabled: boolean; autoUpdate: boolean; needsUpdate: boolean }
    setSize(width: number, height: number): void
    setPixelRatio(ratio: number): void
    setViewport(x: number, y: number, width: number, height: number): void
    setScissor(x: number, y: number, width: number, height: number): void
    setClearColor(color: number, alpha?: number): void
    render(scene: Scene, camera: PerspectiveCamera): void
    dispose(): void
  }

  export class AmbientLight extends Object3D {
    constructor(color?: number, intensity?: number)
  }

  export class DirectionalLight extends Object3D {
    constructor(color?: number, intensity?: number)
    position: Vector3
    target: Object3D
    shadow: {
      mapSize: { set(width: number, height: number): void }
      radius: number
      bias: number
      camera: { left: number; right: number; top: number; bottom: number; near: number; far: number }
    }
    dispose(): void
  }

  export class MeshStandardMaterial {
    constructor(parameters?: {
      map?: CanvasTexture
      color?: number
      metalness?: number
      roughness?: number
    })
    map?: CanvasTexture
    dispose(): void
  }

  export class ShadowMaterial {
    constructor(parameters?: { opacity?: number })
    opacity: number
    dispose(): void
  }

  export class Euler {
    constructor(x?: number, y?: number, z?: number)
    x: number
    y: number
    z: number
    setFromQuaternion(quaternion: Quaternion): this
  }

  export class Quaternion {
    constructor(x?: number, y?: number, z?: number, w?: number)
    clone(): Quaternion
    x: number
    y: number
    z: number
    w: number
    setFromEuler(euler: Euler): this
    setFromAxisAngle(axis: Vector3, angle: number): this
    multiply(quaternion: Quaternion): this
    slerp(target: Quaternion, t: number): this
    setFromUnitVectors(vFrom: Vector3, vTo: Vector3): this
    angleTo(quaternion: Quaternion): number
  }

  export class Vector3 {
    constructor(x?: number, y?: number, z?: number)
    x: number
    y: number
    z: number
    set(x: number, y: number, z: number): this
    copy(vector: Vector3): this
    distanceTo(vector: Vector3): number
    applyMatrix4(matrix: { elements: number[] }): this
    clone(): Vector3
    add(vector: Vector3): this
    sub(vector: Vector3): this
    negate(): this
    dot(vector: Vector3): number
    cross(vector: Vector3): this
    applyEuler(euler: Euler): this
    applyQuaternion(quaternion: Quaternion): this
    length(): number
    angleTo(vector: Vector3): number
    fromBufferAttribute(attribute: BufferAttribute, index: number): this
    divideScalar(scalar: number): this
    normalize(): this
    crossVectors(a: Vector3, b: Vector3): this
    project(camera: PerspectiveCamera): this
  }

  export class Box3 {
    min: Vector3
    max: Vector3
    setFromObject(object: Object3D): this
    isEmpty(): boolean
  }

  export class Mesh<
    TGeometry extends BufferGeometry = BufferGeometry,
    TMaterial extends MeshStandardMaterial | ShadowMaterial = MeshStandardMaterial
  > extends Object3D {
    constructor(geometry: TGeometry, material: TMaterial)
    geometry: TGeometry
    material: TMaterial
  }

  export const MathUtils: {
    clamp(value: number, min: number, max: number): number
    radToDeg(radians: number): number
  }
}

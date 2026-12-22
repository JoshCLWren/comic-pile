import { afterEach, beforeEach, vi } from 'vitest'
import { cast } from '../../utils/cast'

import { createElement } from 'react'
import * as THREE from 'three'
import Dice3D from '../../components/Dice3D'
import { browserDiceResources } from '../../components/diceSceneResources'
import { buildDieSurface } from '../../components/diceGeometry'
import { buildNumberNormals } from '../../components/diceUv'
import { getDiceRenderConfigForSides } from '../../components/diceRenderConfig'
import { getSettledFaceRotation } from '../../components/diceMotion'
import type { Dice3DProps, DiceSide } from '../../components/diceTypes'

export const diceMock = {
  failRenderer: false,
  noMap: false,
  noGeometry: false,
  noMaterial: false,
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
  // SAFETY: the observed mesh and camera are populated by their factories after mount.
  lastMesh: null as THREE.Mesh | null,
  // SAFETY: no camera exists before the first mount.
  lastCamera: null as THREE.PerspectiveCamera | null,
}

class RecordingRenderer {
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

const observedResources: typeof browserDiceResources = {
  renderer: () => new RecordingRenderer(),
  camera(aspect, fov) {
    const camera = browserDiceResources.camera(aspect, fov)
    diceMock.lastCamera = camera
    return camera
  },
  mesh(geometry, material) {
    const mesh = browserDiceResources.mesh(geometry, material)
    diceMock.geometryCounts.push(geometry.getAttribute('position').count)
    const uv = geometry.getAttribute('uv')
    const coords: number[] = []
    for (let i = 0; i < uv.count; i++) coords.push(uv.getX(i), uv.getY(i))
    diceMock.uvBuffers.push(coords)
    const disposeGeometry = geometry.dispose.bind(geometry)
    vi.spyOn(geometry, 'dispose').mockImplementation(() => {
      diceMock.geometryDisposals += 1
      disposeGeometry()
    })
    const disposeMaterial = material.dispose.bind(material)
    vi.spyOn(material, 'dispose').mockImplementation(() => {
      diceMock.materialDisposals += 1
      disposeMaterial()
    })
    vi.spyOn(mesh.rotation, 'set')
    if (diceMock.noMap) material.map = undefined
    if (diceMock.noGeometry) Object.defineProperty(mesh, 'geometry', { value: undefined })
    if (diceMock.noMaterial) Object.defineProperty(mesh, 'material', { value: undefined })
    diceMock.lastMesh = mesh
    return mesh
  },
}

export const ObservedDie = (props: Dice3DProps) => createElement(Dice3D, { ...props, resources: observedResources })

/** Expected winner for a real solid, not the default rotation of a missing normal. */
export function expectedFaceRotation(face: number, sides: DiceSide, art = false) {
  const config = getDiceRenderConfigForSides(sides)
  const cols = Math.ceil(Math.sqrt(sides))
  const rows = Math.ceil(sides / cols)
  const { geometry, frames } = buildDieSurface(sides, { ...config, cols, rows })
  const normals = buildNumberNormals(geometry, cols, rows)
  const rotation = getSettledFaceRotation(face, sides, normals, art ? frames : undefined)
  geometry.dispose()
  return rotation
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

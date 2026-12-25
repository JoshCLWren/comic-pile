import * as THREE from 'three'
import { multiplyMatrices } from './diceArtProjection'
import type { DiceStageView } from './diceStageView'
import { ABOVE, TABLE_DEPTH, type DieView } from './diceThrow'

/** The comic wall is the table: invisible here, it only receives the die's shadow. */
export interface DiceTable {
  /** Stronger and nearer as the die comes down; none while it is held. */
  shade(dieZ: number, thrown: number): void
  dispose(): void
}

export function createDiceTable(scene: THREE.Scene, renderer: THREE.WebGLRenderer): DiceTable {
  const material = new THREE.ShadowMaterial({ opacity: 0 })
  const geometry = new THREE.PlaneGeometry(80, 80)
  const plane = new THREE.Mesh(geometry, material)
  plane.position.z = -TABLE_DEPTH
  plane.receiveShadow = true
  const lamp = new THREE.DirectionalLight(0xffffff, 0.35)
  // Always on: switching a light's shadow on compiles shaders in the middle of the throw.
  lamp.castShadow = true
  lamp.position.set(-5, 7, 16)
  lamp.target.position.set(0, 0, -TABLE_DEPTH)
  lamp.shadow.mapSize.set(1024, 1024)
  lamp.shadow.radius = 4
  lamp.shadow.bias = -0.002
  Object.assign(lamp.shadow.camera, { left: -14, right: 14, top: 14, bottom: -14, near: 1, far: 60 })
  const table = new THREE.Group()
  table.add(plane, lamp, lamp.target)
  scene.add(table)
  const { shadowMap } = renderer
  if (shadowMap) {
    shadowMap.enabled = true
    // Drawn once now, so the first throw does not wait for shaders, and then
    // only while a die is thrown: an idle die costs no shadow work.
    shadowMap.autoUpdate = false
    shadowMap.needsUpdate = true
  }
  plane.onAfterRender = () => { if (material.opacity === 0) plane.visible = false }
  return {
    shade(dieZ, thrown) {
      const height = Math.max(0, Math.min(1, (dieZ + TABLE_DEPTH - 0.6) / TABLE_DEPTH))
      material.opacity = thrown * (0.72 - 0.5 * height)
      plane.visible = thrown > 0
      if (shadowMap) shadowMap.autoUpdate = thrown > 0
    },
    dispose() {
      geometry.dispose()
      material.dispose()
      lamp.dispose()
      scene.remove(table)
    },
  }
}

/** Put the camera at a view. `reach` is its distance from the held die. */
export function placeCamera(camera: THREE.PerspectiveCamera, view: DieView, reach: number): void {
  const distance = view.distance - ABOVE.distance + reach + TABLE_DEPTH
  camera.position.set(view.x, view.y - distance * Math.sin(view.tilt), distance * Math.cos(view.tilt) - TABLE_DEPTH)
  camera.rotation.set(view.tilt, 0, 0)
}

/** The covers a reader sees on the shell's one wall, never a scene still decoding (#8014). */
const PAINTED_GRID = '.app-cover-wall .ambient-cover-canvas:not(.creator-exhibit-staging) .ambient-cover-canvas__grid'

/** Shows the wall of covers through the die's camera, so table and die move as one scene. */
export class ComicWallView {
  private wall: HTMLElement | null = null
  private flat = ''
  private shown = ''

  show(box: HTMLElement, camera: THREE.PerspectiveCamera, stage: DiceStageView, reach: number): void {
    if (!this.wall?.isConnected) {
      this.wall = document.querySelector<HTMLElement>(PAINTED_GRID)
      if (this.wall === null) return
      this.wall.style.transformOrigin = '0 0'
      // Move the painted wall; do not paint every cover again each frame.
      this.wall.style.willChange = 'transform'
    }
    // A resize lays the grid out again under the camera's transform.
    if (this.wall.style.transform !== this.shown) this.flat = this.wall.style.transform
    // One pixel of the wall seen from straight above, on the table.
    const pixel = (Math.tan((camera.fov * Math.PI) / 360) / (stage.boxHeight / 2)) * (reach + TABLE_DEPTH)
    camera.updateMatrixWorld(true)
    const m = multiplyMatrices(camera.projectionMatrix.elements, camera.matrixWorldInverse.elements)
    const [left, top] = [(stage.x - stage.boxWidth / 2) * pixel, (stage.boxHeight / 2 - stage.y) * pixel]
    const corner = [0, 1, 2, 3].map((i) => m[i] * left + m[i + 4] * top - m[i + 8] * TABLE_DEPTH + m[i + 12])
    const { width, height } = stage
    const column = (p: number[]) => [(width * (p[0] + p[3])) / 2, (height * (p[3] - p[1])) / 2, 0, p[3]]
    const values = [
      ...column([0, 1, 2, 3].map((i) => m[i] * pixel)),
      ...column([0, 1, 2, 3].map((i) => -m[i + 4] * pixel)),
      0, 0, corner[3], 0,
      ...column(corner),
    ].map((value) => Number((value / corner[3]).toPrecision(10)))
    // The camera sees the wall from the stage's corner; the wall starts at the screen's.
    const origin = (this.wall.offsetParent ?? this.wall).getBoundingClientRect()
    const die = box.getBoundingClientRect()
    const [x, y] = [die.left + stage.x - origin.left, die.top + stage.y - origin.top]
    this.wall.style.transform =
      `translate(${x}px, ${y}px) matrix3d(${values.join(',')}) translate(${-x}px, ${-y}px) ${this.flat}`
    this.shown = this.wall.style.transform
  }

  reset(): void {
    if (this.wall) {
      if (this.wall.style.transform === this.shown) this.wall.style.transform = this.flat
      this.wall.style.willChange = ''
    }
    this.wall = null
    this.shown = ''
  }
}

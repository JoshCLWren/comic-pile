/**
 * Issue #8014: the wall that leans back under a thrown die is the shell's own
 * full-screen one, which does not start at the stage's corner. Every cover must
 * still land where the die's camera sees that spot on the table (#7522).
 */
import * as THREE from 'three'
import { afterEach, expect, it, vi } from 'vitest'
import { ComicWallView, placeCamera } from '../components/diceTable'
import { ABOVE, TABLE_DEPTH, type DieView } from '../components/diceThrow'

const REACH = 7
const STAGE = { left: 240, top: 120, width: 900, height: 600 }
const BOX = { left: 440, top: 160, width: 500, height: 440 }
const FLAT = 'translateY(-40px)'

afterEach(() => { document.body.innerHTML = '' })

function setUp() {
  document.body.innerHTML = `
    <div class="app-cover-wall">
      <div class="ambient-cover-canvas creator-exhibit-staging"><div class="ambient-cover-canvas__grid" id="next"></div></div>
      <div class="ambient-cover-canvas"><div class="ambient-cover-canvas__grid" id="painted" style="transform: ${FLAT}"></div></div>
    </div>
    <div class="roll-stage"><div id="box"></div></div>`
  const box = document.querySelector<HTMLElement>('#box')!
  vi.spyOn(box, 'getBoundingClientRect').mockReturnValue(new DOMRect(BOX.left, BOX.top, BOX.width, BOX.height))
  const camera = new THREE.PerspectiveCamera(20, STAGE.width / STAGE.height, 0.1, 100)
  const stage = {
    width: STAGE.width, height: STAGE.height, x: STAGE.left - BOX.left, y: STAGE.top - BOX.top,
    boxWidth: BOX.width, boxHeight: BOX.height,
  }
  const grid = document.querySelector<HTMLElement>('#painted')!
  const view = new ComicWallView()
  const show = (pose: DieView) => {
    placeCamera(camera, pose, REACH)
    view.show(box, camera, stage, REACH)
  }
  return { camera, grid, show, view }
}

/** Where the grid's own transform draws a screen point of the flat wall. */
function drawn(transform: string, x: number, y: number) {
  const parts = /^translate\((.+?)px, (.+?)px\) matrix3d\((.+?)\) translate\((.+?)px, (.+?)px\) (.+)$/.exec(transform)
  if (!parts) throw new Error(`Unexpected wall transform: ${transform}`)
  expect(parts[6]).toBe(FLAT)
  const [toX, toY, fromX, fromY] = [parts[1], parts[2], parts[4], parts[5]].map(Number)
  const m = parts[3].split(',').map(Number)
  const [px, py] = [x + fromX, y + fromY]
  const w = m[3] * px + m[7] * py + m[15]
  return [(m[0] * px + m[4] * py + m[12]) / w + toX, (m[1] * px + m[5] * py + m[13]) / w + toY]
}

/** Where the die's camera sees the table spot straight under that screen point. */
function seen(camera: THREE.PerspectiveCamera, x: number, y: number) {
  const pixel = (Math.tan((camera.fov * Math.PI) / 360) / (BOX.height / 2)) * (REACH + TABLE_DEPTH)
  const spot = new THREE.Vector3(
    (x - (BOX.left + BOX.width / 2)) * pixel, (BOX.top + BOX.height / 2 - y) * pixel, -TABLE_DEPTH,
  ).project(camera)
  return [STAGE.left + ((spot.x + 1) / 2) * STAGE.width, STAGE.top + ((1 - spot.y) / 2) * STAGE.height]
}

const SPOTS = [[0, 0], [STAGE.left, STAGE.top], [690, 380], [1300, 800]]

it('leans the painted shell wall exactly as the die camera sees the table', () => {
  const { camera, grid, show } = setUp()
  show({ ...ABOVE, tilt: 0.4, x: 0.3, y: -0.2 })
  for (const [x, y] of SPOTS) {
    const [atX, atY] = drawn(grid.style.transform, x, y)
    const [seenX, seenY] = seen(camera, x, y)
    expect(atX).toBeCloseTo(seenX, 1)
    expect(atY).toBeCloseTo(seenY, 1)
  }
  expect(document.querySelector<HTMLElement>('#next')!.style.transform).toBe('')
})

it('returns to the flat wall, keeping a layout that changed during the throw', () => {
  const { grid, show, view } = setUp()
  show({ ...ABOVE, tilt: 0.4 })
  view.reset()
  expect(grid.style.transform).toBe(FLAT)
  expect(grid.style.willChange).toBe('')

  show({ ...ABOVE, tilt: 0.4 })
  grid.style.transform = 'translateY(-12px)'
  show({ ...ABOVE, tilt: 0.3 })
  expect(grid.style.transform).toMatch(/matrix3d.*translateY\(-12px\)$/)
  view.reset()
  expect(grid.style.transform).toBe('translateY(-12px)')
})

it('follows the art when the shell swaps its canvas during a throw', () => {
  const { grid, show } = setUp()
  show({ ...ABOVE, tilt: 0.4 })
  const next = document.createElement('div')
  next.className = 'ambient-cover-canvas__grid'
  grid.replaceWith(next)
  show({ ...ABOVE, tilt: 0.4 })
  expect(next.style.transform).toContain('matrix3d')
})

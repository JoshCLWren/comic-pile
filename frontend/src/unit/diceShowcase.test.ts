import { describe, expect, it } from 'vitest'
import { Vector3 } from 'three'
import { getFocusedFace, getShowcaseFrame, getShowcaseOrder, SHOWCASE_DWELL_MS, SHOWCASE_TRANSITION_MS } from '../components/diceShowcase'
import type { DiceFaceArt } from '../components/diceTypes'

const step = SHOWCASE_DWELL_MS + SHOWCASE_TRANSITION_MS

describe('comic die showcase', () => {
  it.each([2, 4, 6, 8, 10, 12, 20])('visits every occupied d%i face and loops', (sides) => {
    const art: DiceFaceArt[] = Array.from({ length: sides }, (_, i) => ({ face: i + 1, issueId: i, coverUrl: null }))
    const order = getShowcaseOrder(art, sides, null)
    expect(order).toEqual(art.map((entry) => entry.face))
    expect(order.map((_, i) => getShowcaseFrame(i * step, order, sides, null).face)).toEqual(order)
    expect(getShowcaseFrame(sides * step, order, sides, null).face).toBe(order[0])
  })

  it('skips empty faces and flips the coin in both directions', () => {
    expect(getShowcaseOrder([{ face: 4, issueId: 0, coverUrl: null }], 6, null)).toEqual([4])
    expect(getShowcaseOrder([], 20, null)).toEqual([])
    const order = [1, 2]
    const start = getShowcaseFrame(0, order, 2, null)
    const reverse = getShowcaseFrame(step, order, 2, null)
    const halfway = getShowcaseFrame(SHOWCASE_DWELL_MS + SHOWCASE_TRANSITION_MS / 2, order, 2, null)
    expect(start.rotation.x).toBeCloseTo(0)
    expect(reverse.rotation.x).toBeCloseTo(Math.PI)
    expect(halfway.rotation.x).toBeCloseTo(Math.PI / 2)
    expect(getFocusedFace(order, 2, null, reverse.rotation)).toBe(2)
  })

  it('reports the actual face toward the camera, including cube top and bottom', () => {
    const normals = new Map([[1, new Vector3(0, 0, 1)], [2, new Vector3(0, 1, 0)], [3, new Vector3(0, -1, 0)]])
    expect(getFocusedFace([1, 2, 3], 6, normals, { x: Math.PI / 2, y: 0, z: 0 })).toBe(2)
    expect(getFocusedFace([1, 2, 3], 6, normals, { x: -Math.PI / 2, y: 0, z: 0 })).toBe(3)
  })
})

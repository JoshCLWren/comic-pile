import { describe, expect, it } from 'vitest'
import { Vector3 } from 'three'
import { getFocusedFace, getShowcaseOrder } from '../components/diceShowcase'
import type { DiceFaceArt } from '../components/diceTypes'

describe('dice face focus (#7233)', () => {
  it('derives occupied face order without altering the roll pool', () => {
    const art: DiceFaceArt[] = [
      { face: 3, issueId: 3, coverUrl: null },
      { face: 1, issueId: 1, coverUrl: null },
      { face: 3, issueId: 30, coverUrl: null },
      { face: 2, issueId: 2, coverUrl: null },
    ]
    expect(getShowcaseOrder(art, 6, null)).toEqual([1, 2, 3])
    expect(getShowcaseOrder([], 20, null)).toEqual([])
    expect(getShowcaseOrder([{ face: 4, issueId: 0, coverUrl: null }], 6, null)).toEqual([4])
  })

  it('reports the actual face toward the camera, including cube top and bottom', () => {
    const normals = new Map([[1, new Vector3(0, 0, 1)], [2, new Vector3(0, 1, 0)], [3, new Vector3(0, -1, 0)]])
    expect(getFocusedFace([1, 2, 3], 6, normals, { x: Math.PI / 2, y: 0, z: 0 })).toBe(2)
    expect(getFocusedFace([1, 2, 3], 6, normals, { x: -Math.PI / 2, y: 0, z: 0 })).toBe(3)
  })

  it('identifies the front/back face of a d2 from its rotation', () => {
    expect(getFocusedFace([1, 2], 2, null, { x: 0, y: 0, z: 0 })).toBe(1)
    expect(getFocusedFace([1, 2], 2, null, { x: Math.PI, y: 0, z: 0 })).toBe(2)
  })
})

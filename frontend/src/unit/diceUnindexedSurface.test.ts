import { expect, it } from 'vitest'
import { buildDieSurface, buildFaceFramesForDie } from '../components/diceGeometry'
import { getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { buildNumberNormals } from '../components/diceUv'

it('registers the same six numbered faces and normals with or without an index buffer', () => {
  const { geometry, frames } = buildDieSurface(6, { ...getDiceRenderConfigForSides(6), cols: 3, rows: 2 })
  const plain = geometry.toNonIndexed()
  expect(plain.getIndex()).toBeNull()
  expect([...frames.keys()].sort()).toEqual([1, 2, 3, 4, 5, 6])
  expect(buildFaceFramesForDie(plain, 3, 2, 6)).toEqual(frames)
  expect(buildNumberNormals(plain, 3, 2)).toEqual(buildNumberNormals(geometry, 3, 2))
  plain.dispose()
  geometry.dispose()
})

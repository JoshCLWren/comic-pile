import { describe, expect, it } from 'vitest'
import { Euler, Quaternion, Vector3 } from 'three'
import { buildDieSurface } from '../components/diceGeometry'
import { getSettledFaceRotation } from '../components/diceMotion'
import { getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { getNumberFromUv } from '../components/diceUv'

describe.each([2, 4, 6, 8, 10, 12, 20] as const)('d%i exterior cover registration', (sides) => {
  const cols = Math.ceil(Math.sqrt(sides))
  const rows = Math.ceil(sides / cols)
  const { geometry, frames } = buildDieSurface(sides, { ...getDiceRenderConfigForSides(sides), cols, rows })

  it('maps increasing texture U and V right-handed on every numbered exterior triangle', () => {
    const positions = geometry.getAttribute('position')
    const uv = geometry.getAttribute('uv')
    const indices = geometry.getIndex()
    const seen = new Set<number>()
    for (let i = 0; i < (indices?.count ?? positions.count); i += 3) {
      const [a, b, c] = [0, 1, 2].map(j => indices?.getX(i + j) ?? i + j)
      const det = (uv.getX(b) - uv.getX(a)) * (uv.getY(c) - uv.getY(a))
        - (uv.getX(c) - uv.getX(a)) * (uv.getY(b) - uv.getY(a))
      // The unpainted coin rim and the points of the bar sample one UV.
      if ((sides === 2 || sides === 4) && det === 0) continue
      const point = (index: number) => new Vector3().fromBufferAttribute(positions, index)
      const pa = point(a)
      const outward = point(b).sub(pa).cross(point(c).sub(pa)).dot(pa)
      const face = getNumberFromUv((uv.getX(a) + uv.getX(b) + uv.getX(c)) / 3,
        (uv.getY(a) + uv.getY(b) + uv.getY(c)) / 3, cols, rows)
      expect(outward, `face ${face}: geometric winding as seen from outside`).toBeGreaterThan(0)
      expect(det, `face ${face}: atlas orientation`).toBeGreaterThan(0)
      seen.add(face)
    }
    expect(seen.size).toBe(sides)
  })

  it('lands each winning face toward the viewer with upright, unmirrored cover art', () => {
    expect(frames.size).toBe(sides)
    for (const [face, frame] of frames) {
      const target = getSettledFaceRotation(face, sides, new Map(), frames)
      const q = new Quaternion().setFromEuler(new Euler(target.x, target.y, target.z))
      const n = new Vector3(...frame.normal)
      const right = new Vector3(...frame.axisU)
      const up = new Vector3(...frame.axisV)
      expect(n.dot(new Vector3(...frame.center)), `face ${face}: exterior`).toBeGreaterThan(0)
      expect(right.clone().cross(up).dot(n), `face ${face}: art determinant`).toBeCloseTo(1)
      expect(n.applyQuaternion(q).z, `face ${face}: front`).toBeCloseTo(1)
      expect(up.applyQuaternion(q).y, `face ${face}: up`).toBeGreaterThan(Math.cos(Math.PI / 36))
      expect(right.applyQuaternion(q).x, `face ${face}: right`).toBeGreaterThan(0)
    }
  })
})

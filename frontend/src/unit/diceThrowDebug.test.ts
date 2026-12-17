import { it } from 'vitest'
import * as THREE from 'three'

function qFromEuler(e: any): [number, number, number, number] {
  const [a, b, c] = [e.x / 2, e.y / 2, e.z / 2]
  const [ca, cb, cc] = [Math.cos(a), Math.cos(b), Math.cos(c)]
  const [sa, sb, sc] = [Math.sin(a), Math.sin(b), Math.sin(c)]
  return [sa * cb * cc + ca * sb * sc, ca * sb * cc - sa * cb * sc, sa * cb * sc + ca * sb * cc, ca * cb * cc - sa * sb * sc]
}
function mul(p: any, q: any) {
  return [
    p[3] * q[0] + p[0] * q[3] + p[1] * q[2] - p[2] * q[1],
    p[3] * q[1] - p[0] * q[2] + p[1] * q[3] + p[2] * q[0],
    p[3] * q[2] + p[0] * q[1] - p[1] * q[0] + p[2] * q[3],
    p[3] * q[3] - p[0] * q[0] - p[1] * q[1] - p[2] * q[2],
  ]
}
function targetVector(q: any, target: any) {
  const p = mul([-q[0], -q[1], -q[2], q[3]], target)
  const sign = p[3] < 0 ? -1 : 1
  const v = [p[0] * sign, p[1] * sign, p[2] * sign]
  const length = Math.hypot(...v)
  if (length < 1e-12) return { angle: 0, length }
  const angle = 2 * Math.atan2(length, Math.max(0, p[3] * sign))
  return { angle, length }
}

it('debug targetVector', () => {
  const START = { x: 0.83, y: 0.21, z: -0.91 }
  const TARGET = { x: -0.37, y: 1.24, z: 0.52 }
  const q = qFromEuler(START)
  const t = qFromEuler(TARGET)
  const qT = new THREE.Quaternion(...q)
  const tT = new THREE.Quaternion(...t)
  const tv = targetVector(q, t)
  console.log({ three: qT.angleTo(tT), targetVector: tv.angle, length: tv.length, p3dot: q[3] * t[3] - q[0] * t[0] - q[1] * t[1] - q[2] * t[2] })
})

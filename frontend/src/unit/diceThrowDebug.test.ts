import { it } from 'vitest'
import * as THREE from 'three'

type Q = readonly [number, number, number, number]
function mul(p: Q, q: Q): Q {
  return [
    p[3] * q[0] + p[0] * q[3] + p[1] * q[2] - p[2] * q[1],
    p[3] * q[1] - p[0] * q[2] + p[1] * q[3] + p[2] * q[0],
    p[3] * q[2] + p[0] * q[1] - p[1] * q[0] + p[2] * q[3],
    p[3] * q[3] - p[0] * q[0] - p[1] * q[1] - p[2] * q[2],
  ]
}
function targetVector(q: Q, target: Q) {
  const p = mul([-q[0], -q[1], -q[2], q[3]], target)
  const sign = p[3] < 0 ? -1 : 1
  const v = [p[0] * sign, p[1] * sign, p[2] * sign]
  const length = Math.hypot(v[0], v[1], v[2])
  if (length < 1e-12) return [0, 0, 0]
  const angle = 2 * Math.atan2(length, Math.max(0, p[3] * sign))
  const scale = angle / length
  return [v[0] * scale, v[1] * scale, v[2] * scale]
}
function fromVector(v: number[]): Q {
  const angle = Math.hypot(v[0], v[1], v[2])
  if (angle < 1e-12) return [0, 0, 0, 1]
  const s = Math.sin(angle / 2) / angle
  return [v[0] * s, v[1] * s, v[2] * s, Math.cos(angle / 2)]
}

it('debug composition', () => {
  let worst = 0
  let worstPair: any = null
  for (let i = 0; i < 2000; i++) {
    const a = new THREE.Quaternion().setFromEuler(new THREE.Euler(i * 0.31, i * 0.17, i * 0.11))
    const b = new THREE.Quaternion().setFromEuler(new THREE.Euler(i * 0.07 + 0.5, i * 0.23 + 1.2, i * 0.13 + 0.9))
    const q: Q = [a.x, a.y, a.z, a.w]
    const t: Q = [b.x, b.y, b.z, b.w]
    const v = targetVector(q, t)
    const next = mul(q, fromVector(v))
    const nq = new THREE.Quaternion(...next)
    const error = nq.angleTo(b)
    if (error > worst) { worst = error; worstPair = { angle: targetVector(q, t).length, error, v } }
  }
  console.log({ worst, worstPair })
})

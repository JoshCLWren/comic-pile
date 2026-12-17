import { it } from 'vitest'
import { peekTargetVector, advanceDiceThrow, createDiceThrow, SPIN_DURATION_MS, type DiceThrowState } from '../components/diceMotion'
import * as THREE from 'three'

const FRAME = 16
const START = { x: 0.61, y: -0.24, z: 0.18 }
const TARGET = { x: -0.37, y: 1.24, z: 0.52 }
const LAUNCH = { x: 0.45, y: -0.25, seed: 12345 }

function qFromEuler(e: any): THREE.Quaternion {
  return new THREE.Quaternion().setFromEuler(new THREE.Euler(e.x, e.y, e.z))
}
function quatFromEuler(e: any): any {
  const [x, y, z] = [e.x / 2, e.y / 2, e.z / 2]
  const [a, b, c] = [Math.cos(x), Math.cos(y), Math.cos(z)]
  const [d, f, g] = [Math.sin(x), Math.sin(y), Math.sin(z)]
  return [d * b * c + a * f * g, a * f * c - d * b * g, a * b * g + d * f * c, a * b * c - d * f * g]
}

it('debug', () => {
  let state: DiceThrowState | null = null
  const tq = quatFromEuler(TARGET)
  for (let now = 0; now <= SPIN_DURATION_MS + 64; now += FRAME) {
    if (!state) state = createDiceThrow(START, LAUNCH)
    const frame = advanceDiceThrow(state, FRAME, now, now >= 32 ? TARGET : null)
    state = frame.state
    if (now % 64 === 0 || frame.settled) {
      const q = state.quaternion as any
      const internal = Math.hypot(...(peekTargetVector(q, tq) as any))
      const three = new THREE.Quaternion(...q).angleTo(qFromEuler(TARGET))
      console.log({ now, internal: internal.toFixed(4), three: three.toFixed(4), omega: Math.hypot(...(state.omega as any)).toFixed(4), settled: frame.settled })
    }
    if (frame.settled) break
  }
})

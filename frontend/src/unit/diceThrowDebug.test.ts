import { it } from 'vitest'
import { advanceDiceThrow, createDiceThrow, SPIN_DURATION_MS, type DiceThrowState } from '../components/diceMotion'
import * as THREE from 'three'

const FRAME = 16
const START = { x: 0.61, y: -0.24, z: 0.18 }
const TARGET = { x: -0.37, y: 1.24, z: 0.52 }
const LAUNCH = { x: 0.45, y: -0.25, seed: 12345 }

function qFromEuler(e: any): THREE.Quaternion {
  return new THREE.Quaternion().setFromEuler(new THREE.Euler(e.x, e.y, e.z))
}

it('debug', () => {
  let state: DiceThrowState | null = null
  const rows: any[] = []
  for (let now = 0; now <= SPIN_DURATION_MS + 64; now += FRAME) {
    if (!state) state = createDiceThrow(START, LAUNCH)
    const frame = advanceDiceThrow(state, FRAME, now, now >= 32 ? TARGET : null)
    state = frame.state
    const q = new THREE.Quaternion(...(state.quaternion as any))
    rows.push({
      now,
      remaining: q.angleTo(qFromEuler(TARGET)).toFixed(3),
      omega: Math.hypot(...(state.omega as any)).toFixed(4),
      travelled: (state as any).travelled.toFixed(2),
      settled: frame.settled,
      rotY: frame.rotation.y.toFixed(3),
    })
    if (frame.settled) break
  }
  console.log(rows.filter((r, i) => i % 8 === 0 || i > rows.length - 8))
})
